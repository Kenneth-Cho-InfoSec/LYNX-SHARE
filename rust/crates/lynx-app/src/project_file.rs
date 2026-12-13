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
use lynx_core::song::automation::{Automation, AutomationLink, AutomationPoint, AutomationTarget, AutomationTargetKind, PatternEvents};
use lynx_core::song::channel::{AraDocumentArchive, ChannelDef, InstrumentKind, PluginRef, SamplerSettings, SampleZone, SynthSettings};
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::clipenv;
use lynx_core::song::groove;
use lynx_core::song::links::{
    AutomationLane, ClipEnvelope, ModKind, ModRoute, ModShape, Modulator, PlaylistTrackMode, Press, Motion, Sync, TrackPerformance,
};
use lynx_core::song::marker::Marker;
use lynx_core::song::mixer::{EffectBranch, EffectLink, EffectSlot, MAX_EFFECT_PARAMS, MixerTrack, PatchNode, PatcherDoc};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::playlist::{PlaylistTrack, TrackVersion};
use lynx_core::song::project::{
    Arrangement, ClipFollow, ClipGrid, ClipGridScene, ClipGridSlot, FollowKind, Groove, GrooveBase, GroovePoint,
    GroovePool, LaunchMode, LaunchQuant, OutputMode, PlayMode, SessionCue, SessionInfo, SessionMixerView,
    SessionParticipant, SongChord, SongSection,
};
use lynx_core::song::song::{InitialValue, Song};
use lynx_core::song::values::{
    ChannelLfo, LFO_TARGETS, ModEnvelope, PatchParam, PatchWire, PatchWireKind, PatchZone, SurfaceControl,
    SurfaceControlKind, SynthOscillator, WarpPoint, Waveform,
};
use lynx_core::song::video::{VideoClip, VideoSettings, VideoTrack};
use lynx_core::videotime::{rate_from_id, rate_id};
use lynx_formats::model::{
    ChannelInfo, ClipInfo, ClipKind as ModelClipKind, MemoryProject, NoteInfo, PatternInfo, TrackInfo,
};
use lynx_platform::theme_settings::{Json, parse};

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
    let root = parse(json).ok_or_else(|| "invalid JSON".to_owned())?;
    if as_str(get(&root, "format")) != "lynx-mixer-track" {
        return Err("not a LYNX SHARE mixer track state".into());
    }
    let track = get(&root, "track").ok_or_else(|| "not a LYNX SHARE mixer track state".to_owned())?;
    Ok(mixer_from_json(track))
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
    g.slots = slots;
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
            Json::Array(items) if items.first().is_some_and(Json::is_array) => items.first(),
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
            let text = if c.note > 0 { notes.get((c.note - 1) as usize) } else { None }?;
            (!text.is_empty()).then(|| arr(vec![integer(i as i64), text(text)]))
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
    let node = |x: i64| if x >= 0 && x < node_count { x as i32 } else { -1 };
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
        let mut node = PatchNode {
            generator: as_bool(get(n, "generator"), false),
            label: as_str(get(n, "label")),
            x: as_f64(get(n, "x"), 0.0) as f32,
            y: as_f64(get(n, "y"), 0.0) as f32,
            ..PatchNode::default()
        };
        if let Some(e) = get(n, "effect") {
            if let Some(effect) = effect_from_json(e) {
                node.effect = effect;
            }
        }
        if let Some(c) = get(n, "channel") {
            node.channel = channel_from_json(c);
        }
        for p in list(get(n, "paramIns")) {
            node.param_ins.push(p.as_f64() as i32);
        }
        for p in list(get(n, "paramOuts")) {
            node.param_outs.push(p.as_f64() as i32);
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
            zone: as_i64(a.get(8), -1) as i32,
            pan: as_f64(a.get(9), 0.0) as f32,
            gain_source: as_i64(a.get(10), -1) as i32,
            ..PatchWire::default()
        };
        if let Some(Json::Array(curve)) = a.get(7) {
            wire.curve = curve.iter().map(|x| x.as_f64() as f32).collect();
        }
        d.wires.push(wire);
    }
    for p in list(get(v, "published")) {
        let Json::Array(a) = p else { continue };
        if a.len() >= 2 {
            let mut param = PatchParam { node: as_i64(a.first(), -1) as i32, param: as_i64(a.get(1), 0) as i32, ..PatchParam::default() };
            if let Some(Json::Array(curve)) = a.get(2) {
                param.curve = curve.iter().map(|x| x.as_f64() as f32).collect();
            }
            param.name = a.get(3).map(|x| x.as_str().to_owned()).unwrap_or_default();
            d.published.push(param);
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
        d.output_tracks.push(x.as_f64() as i32);
    }
    for x in list(get(v, "fromMidiPorts")) {
        d.from_midi_ports.push(x.as_f64() as i32);
    }
    for x in list(get(v, "toMidiPorts")) {
        d.to_midi_ports.push(x.as_f64() as i32);
    }
    d.from_notes_hidden = as_bool(get(v, "fromNotesHidden"), false);
    for s in list(get(v, "surface")) {
        let Json::Array(a) = s else { continue };
        if a.len() < 10 {
            continue;
        }
        let kind = match as_i64(a.first(), 0) {
            1 => SurfaceControlKind::Slider,
            2 => SurfaceControlKind::Button,
            3 => SurfaceControlKind::CheckBox,
            4 => SurfaceControlKind::Xy,
            _ => SurfaceControlKind::Knob,
        };
        d.surface.push(SurfaceControl {
            kind,
            name: a[1].as_str().to_owned(),
            value: a[2].as_f64() as f32,
            value_y: a[3].as_f64() as f32,
            x: a[4].as_f64() as f32,
            y: a[5].as_f64() as f32,
            size: a[6].as_f64() as f32,
            midi_number: a[7].as_f64() as i32,
            midi_low: a[8].as_f64() as i32,
            midi_high: a[9].as_f64() as i32,
            ..SurfaceControl::default()
        });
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
    let playlist_notes = clip_notes_rows(&song.playlist, &song.clip_notes);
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
            .any(|a| !a.markers.is_empty() || !a.sections.is_empty() || !a.chords.is_empty())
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

    root.push(("mode", text(if song.mode == PlayMode::Song { "song" } else { "pattern" })));
    if song.loop_start != 0 || song.loop_end != 0 {
        root.push(("loop", arr(vec![integer(song.loop_start), integer(song.loop_end)])));
    }
    if song.loop_off {
        root.push(("loopOff", flag(true)));
    }
    if !song.project_id.is_empty() {
        root.push(("projectId", text(&song.project_id)));
    }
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
    o.push(("sampler", sampler_to_json(&c.sampler)));
    o.push(("synth", synth_to_json(&c.synth)));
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
    if let Some(s) = get(v, "sampler") {
        sampler_from_json(s, &mut c.sampler);
    }
    if let Some(s) = get(v, "synth") {
        synth_from_json(s, &mut c.synth);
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
    for v in list(get(&root, "playlist")) {
        if let Some(mut clip) = clip_from_json(v, clip_envelope_count) {
            if clip.groove != 0 && (clip.kind != ClipKind::Pattern || groove::find(&song.grooves, clip.groove).is_none()) {
                clip.groove = 0;
            }
            song.playlist.push(clip);
        }
    }
    apply_clip_notes(get(&root, "playlistClipNotes"), &mut song.playlist, &mut song.clip_notes);
    for v in list(get(&root, "mixer")) {
        song.mixer.push(mixer_from_json(v));
    }

    for v in list(get(&root, "automations")) {
        song.automations.push(automation_from_json(v));
    }
    if let Some(Json::Array(arrangements)) = get(&root, "arrangements") {
        song.arrangements = arrangements.iter().map(arrangement_from_json).collect();
    }
    song.current_arrangement = as_i64(get(&root, "currentArrangement"), 0) as i32;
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

    song.mode = if as_str(get(&root, "mode")) == "song" { PlayMode::Song } else { PlayMode::Pattern };
    if let Some(Json::Array(loop_points)) = get(&root, "loop") {
        if loop_points.len() == 2 {
            song.loop_start = as_i64(Some(&loop_points[0]), 0);
            song.loop_end = as_i64(Some(&loop_points[1]), 0);
        }
    }
    song.loop_off = as_bool(get(&root, "loopOff"), false);
    song.project_id = as_str(get(&root, "projectId"));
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
        rack.variations.push(RackVariation { name: "Bright", values: [80.0, -1.0, ..Default::default()], has: [true, false, ..Default::default()] });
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
}
