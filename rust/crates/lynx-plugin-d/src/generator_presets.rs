//! The user's own presets of LYNX's built-in generators (port of `src/core/GeneratorPresets.{h,cpp}`).
//!
//! A preset holds the generator's whole sound: the instrument fields a `.lynx` project stores for the channel and
//! that loading an FL preset replaces. The channel's own settings stay. The file is a small text file,
//! [`EXTENSION`], in `<settings>/Presets/Plugins/Generators/<generator>/`. Float values are written as their exact
//! bits, so a save and a load give back the identical state.

use std::collections::BTreeMap;

use lynx_core::song::{ChannelDef, InstrumentKind, SampleZone, SynthSettings, Waveform};

use crate::plugin_presets;

pub const EXTENSION: &str = ".lynxpreset";
pub const HEADER: &str = "LYNX generator preset 1";
/// The folder under the plugin presets folder that holds every generator's own folder.
pub const GENERATORS_FOLDER: &str = "Generators";

/// Every generator kind with its id (the ids `.lynx` projects write).
const IDS: &[(InstrumentKind, &str)] = &[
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
    (InstrumentKind::KeplerExo, "keplerexo"),
    (InstrumentKind::Wavetraveller, "wavetraveller"),
    (InstrumentKind::Fruityslicer, "fruityslicer"),
    (InstrumentKind::Slicex, "slicex"),
    (InstrumentKind::Fpc, "fpc"),
    (InstrumentKind::PocketSuperSaw, "pocketsupersaw"),
    (InstrumentKind::Tetra, "tetra"),
    (InstrumentKind::Helix, "helix"),
    (InstrumentKind::Braid, "braid"),
    (InstrumentKind::LynxModel, "lynxmodel"),
];

/// The FL instrument engines' names and preset folders (`natives::instrumentEngines`), for the kinds it lists.
const ENGINES: &[(InstrumentKind, &str, &str)] = &[
    (InstrumentKind::Threeosc, "3x Osc", "3x Osc"),
    (InstrumentKind::Sytrus, "Sytrus", "Sytrus"),
    (InstrumentKind::Harmor, "Harmor", "Harmor"),
    (InstrumentKind::Harmless, "Harmless", "Harmless"),
    (InstrumentKind::Gms, "GMS", "GMS"),
    (InstrumentKind::Morphine, "Morphine", "Morphine"),
    (InstrumentKind::Ogun, "Ogun", "Ogun"),
    (InstrumentKind::Autogun, "Autogun", ""),
    (InstrumentKind::Toxic, "Toxic Biohazard", "Toxic Biohazard"),
    (InstrumentKind::Poizone, "PoiZone", "PoiZone"),
    (InstrumentKind::Sakura, "Sakura", "Sakura"),
    (InstrumentKind::Kepler, "Kepler", "Kepler"),
    (InstrumentKind::KeplerExo, "Kepler Exo", "Kepler Exo"),
    (InstrumentKind::Transistorbass, "Transistor Bass", "Transistor Bass"),
    (InstrumentKind::Boobass, "BooBass", ""),
    (InstrumentKind::Simsynth, "SimSynth", "SimSynth"),
    (InstrumentKind::Minisynth, "MiniSynth", "MiniSynth"),
    (InstrumentKind::PocketSuperSaw, "Pocket SuperSaw", ""),
    (InstrumentKind::Tetra, "Tetra", ""),
    (InstrumentKind::Helix, "Helix", ""),
    (InstrumentKind::Braid, "Braid", ""),
    (InstrumentKind::LynxModel, "LYNX Model", ""),
    (InstrumentKind::Dx10, "Fruity DX10", "Fruity DX10"),
    (InstrumentKind::Plucked, "Plucked!", "Plucked!"),
    (InstrumentKind::Sawer, "Sawer", "Sawer"),
    (InstrumentKind::Beepmap, "BeepMap", "BeepMap"),
    (InstrumentKind::Flkeys, "FL Keys", "FL Keys"),
    (InstrumentKind::Slayer, "FL Slayer", "FL Slayer"),
    (InstrumentKind::Granulizer, "Fruity Granulizer", "Fruity Granulizer"),
    (InstrumentKind::Wavetraveller, "Wave Traveller", "Wave Traveller"),
    (InstrumentKind::Fruityslicer, "Fruity Slicer", "Fruity Slicer"),
    (InstrumentKind::Slicex, "Slicex", ""),
    (InstrumentKind::Drumaxx, "Drumaxx", "Drumaxx"),
    (InstrumentKind::Drumsynth, "Fruity DrumSynth Live", ""),
    (InstrumentKind::Drumpad, "Drumpad", "Drumpad"),
    (InstrumentKind::Fpc, "FPC", "FPC"),
    (InstrumentKind::Directwave, "DirectWave", ""),
    (InstrumentKind::Fruitkick, "Fruit Kick", "Fruit Kick"),
    (InstrumentKind::Bassdrum, "BassDrum", "BassDrum"),
];

fn engine_entry(kind: InstrumentKind) -> Option<&'static (InstrumentKind, &'static str, &'static str)> {
    ENGINES.iter().find(|&&(k, _, _)| k == kind)
}

/// The generator's id in the file (`"dx10"`, `"threeosc"`…); empty when unknown.
pub fn kind_id(kind: InstrumentKind) -> String {
    IDS.iter()
        .find(|&&(k, _)| k == kind)
        .map(|&(_, id)| id.to_owned())
        .unwrap_or_default()
}

pub fn kind_from_id(id: &str) -> Option<InstrumentKind> {
    IDS.iter().find(|&&(_, name)| name == id).map(|&(k, _)| k)
}

/// The generator's English name: its presets' folder (`"Fruity DX10"`, `"3x Osc"`, `"Synth"`…).
pub fn engine_name(kind: InstrumentKind) -> String {
    if let Some(&(_, name, _)) = engine_entry(kind) {
        return name.to_owned();
    }
    match kind {
        InstrumentKind::Synth => "Synth",
        InstrumentKind::Drumsynth => "DrumSynth Live",
        InstrumentKind::MidiOut => "MIDI Out",
        InstrumentKind::Autogun => "Autogun",
        InstrumentKind::Directwave => "DirectWave",
        InstrumentKind::Soundfont => "LYNX Soundfont",
        _ => return kind_id(kind),
    }
    .to_owned()
}

/// The folder under `Plugin presets\Generators` that holds a kind's presets (empty = none).
pub fn preset_folder_of(kind: InstrumentKind) -> &'static str {
    if kind == InstrumentKind::MidiOut {
        return "MIDI Out";
    }
    engine_entry(kind).map(|&(_, _, folder)| folder).unwrap_or("")
}

/// The folder name for those presets (the name made safe for every file system).
pub fn folder_name(kind: InstrumentKind) -> String {
    plugin_presets::folder_name_for(&engine_name(kind))
}

/// Whether a generator's channel window has a preset box, so its user presets can be saved there.
pub fn can_save(kind: InstrumentKind) -> bool {
    kind == InstrumentKind::Synth
        || !preset_folder_of(kind).is_empty()
        || lynx_platform::lynx_banks::has_bank(kind)
        // DrumSynth Live's bank is registered by `lynx-plugin-c`, which this crate does not depend on; the
        // C++ bank registry has it, so the channel window there has a preset box.
        || kind == InstrumentKind::Drumsynth
}

/// A generator preset: its name, the generator and the sound fields it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub kind: InstrumentKind,
    pub sound: ChannelDef,
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for i in (0..data.len()).step_by(3) {
        let size = data.len();
        let v = ((data[i] as u32) << 16)
            | (if i + 1 < size { (data[i + 1] as u32) << 8 } else { 0 })
            | (if i + 2 < size { data[i + 2] as u32 } else { 0 });
        out.push(B64[((v >> 18) & 63) as usize] as char);
        out.push(B64[((v >> 12) & 63) as usize] as char);
        out.push(if i + 1 < size { B64[((v >> 6) & 63) as usize] as char } else { '=' });
        out.push(if i + 2 < size { B64[(v & 63) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0i32;
    for c in text.bytes() {
        if c == b'=' || c == b' ' || c == b'\r' || c == b'\n' || c == b'\t' {
            continue;
        }
        let at = B64.iter().position(|&b| b == c)? as u32;
        acc = (acc << 6) | at;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// A value on one line: newlines and backslashes escaped, so a name or path never ends a line early.
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some(n) => out.push(n),
            None => out.push('\\'),
        }
    }
    out
}

/// Floats as their exact bits (8 hex digits): a load gives back the very same value, whatever the locale.
fn float_token(v: f32) -> String {
    format!("{:08x}", v.to_bits())
}

fn parse_float_token(t: &str) -> Option<f32> {
    if t.len() != 8 {
        return None;
    }
    let mut bits = 0u32;
    for c in t.bytes() {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => return None,
        };
        bits = (bits << 4) | d as u32;
    }
    Some(f32::from_bits(bits))
}

fn parse_int(t: &str) -> Option<i64> {
    let (negative, digits) = match t.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, t),
    };
    if digits.is_empty() {
        return None;
    }
    let mut out: i64 = 0;
    for c in digits.bytes() {
        if !c.is_ascii_digit() || out > 1_000_000_000_000_000 {
            return None;
        }
        out = out * 10 + (c - b'0') as i64;
    }
    Some(if negative { -out } else { out })
}

fn tokens(s: &str) -> Vec<&str> {
    s.split(|c: char| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
        .filter(|t| !t.is_empty())
        .collect()
}

fn wave_index(w: Waveform) -> i32 {
    match w {
        Waveform::Sine => 0,
        Waveform::Triangle => 1,
        Waveform::Saw => 2,
        Waveform::Square => 3,
        Waveform::Noise => 4,
        Waveform::Spectral => 5,
    }
}

fn wave_from(x: i32) -> Option<Waveform> {
    Some(match x {
        0 => Waveform::Sine,
        1 => Waveform::Triangle,
        2 => Waveform::Saw,
        3 => Waveform::Square,
        4 => Waveform::Noise,
        5 => Waveform::Spectral,
        _ => return None,
    })
}

struct TokenWriter {
    out: String,
}

impl TokenWriter {
    fn put(&mut self, t: &str) {
        if !self.out.is_empty() {
            self.out.push(' ');
        }
        self.out.push_str(t);
    }
    fn f(&mut self, v: f32) {
        self.put(&float_token(v));
    }
    fn i(&mut self, v: i32) {
        self.put(&v.to_string());
    }
    fn b(&mut self, v: bool) {
        self.put(if v { "1" } else { "0" });
    }
    fn wave(&mut self, w: Waveform) {
        self.put(&wave_index(w).to_string());
    }
}

struct TokenReader<'a> {
    list: Vec<&'a str>,
    at: usize,
    ok: bool,
}

impl<'a> TokenReader<'a> {
    fn next(&mut self) -> Option<&'a str> {
        let t = self.list.get(self.at).copied();
        self.at += 1;
        if t.is_none() {
            self.ok = false;
        }
        t
    }
    fn f(&mut self, v: &mut f32) {
        match self.next().and_then(parse_float_token) {
            Some(x) => *v = x,
            None => self.ok = false,
        }
    }
    fn i(&mut self, v: &mut i32) {
        match self.next().and_then(parse_int) {
            Some(x) if (-2147483647..=2147483647).contains(&x) => *v = x as i32,
            _ => self.ok = false,
        }
    }
    fn b(&mut self, v: &mut bool) {
        let mut x = 0;
        self.i(&mut x);
        *v = x != 0;
    }
    fn wave(&mut self, w: &mut Waveform) {
        let mut x = 0;
        self.i(&mut x);
        match wave_from(x) {
            Some(got) => *w = got,
            None => self.ok = false,
        }
    }
}

fn envelope_fields(io: &mut impl Io, e: &mut lynx_core::song::ModEnvelope) {
    io.f(&mut e.amount);
    io.f(&mut e.attack);
    io.f(&mut e.hold);
    io.f(&mut e.decay);
    io.f(&mut e.sustain);
    io.f(&mut e.release);
    io.i(&mut e.shape);
}

trait Io {
    fn f(&mut self, v: &mut f32);
    fn i(&mut self, v: &mut i32);
    fn b(&mut self, v: &mut bool);
    fn wave(&mut self, v: &mut Waveform);
}

impl Io for TokenWriter {
    fn f(&mut self, v: &mut f32) {
        TokenWriter::f(self, *v);
    }
    fn i(&mut self, v: &mut i32) {
        TokenWriter::i(self, *v);
    }
    fn b(&mut self, v: &mut bool) {
        TokenWriter::b(self, *v);
    }
    fn wave(&mut self, v: &mut Waveform) {
        TokenWriter::wave(self, *v);
    }
}

impl Io for TokenReader<'_> {
    fn f(&mut self, v: &mut f32) {
        TokenReader::f(self, v);
    }
    fn i(&mut self, v: &mut i32) {
        TokenReader::i(self, v);
    }
    fn b(&mut self, v: &mut bool) {
        TokenReader::b(self, v);
    }
    fn wave(&mut self, v: &mut Waveform) {
        TokenReader::wave(self, v);
    }
}

/// The synth's settings apart from its four 256-value tables (those have their own lines, only when used).
fn synth_fields(io: &mut impl Io, s: &mut SynthSettings) {
    for o in &mut s.osc {
        io.wave(&mut o.wave);
        io.i(&mut o.octave);
        io.f(&mut o.detune);
        io.f(&mut o.level);
        io.i(&mut o.semitones);
        io.f(&mut o.pan);
    }
    io.f(&mut s.attack);
    io.f(&mut s.decay);
    io.f(&mut s.sustain);
    io.f(&mut s.release);
    io.f(&mut s.cutoff);
    io.f(&mut s.resonance);
    io.i(&mut s.filter_type);
    io.b(&mut s.ladder);
    io.i(&mut s.chorus);
    io.f(&mut s.stereo_tremolo);
    io.f(&mut s.vibrato_cents);
    io.f(&mut s.key_track);
    io.f(&mut s.sweep);
    io.f(&mut s.sweep_time);
    for g in &mut s.band_gain {
        io.f(g);
    }
    envelope_fields(io, &mut s.filter_env);
    envelope_fields(io, &mut s.pitch_env);
    for l in &mut s.lfo {
        io.f(&mut l.amount);
        io.f(&mut l.period);
        io.b(&mut l.sync);
        io.i(&mut l.shape);
        io.f(&mut l.delay);
        io.f(&mut l.attack);
        io.b(&mut l.global);
        io.b(&mut l.seconds_timing);
    }
    io.b(&mut s.mono);
    io.b(&mut s.porta);
    io.f(&mut s.porta_beats);
    io.b(&mut s.am);
    io.b(&mut s.ring);
    io.f(&mut s.fm);
    io.f(&mut s.fm_decay);
    io.f(&mut s.fm_sustain);
}

fn float_list(v: &[f32]) -> String {
    v.iter().map(|&x| float_token(x)).collect::<Vec<_>>().join(" ")
}

fn read_floats(value: &str) -> Option<Vec<f32>> {
    tokens(value).into_iter().map(parse_float_token).collect()
}

fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn copy_sound(from: &ChannelDef, to: &mut ChannelDef) {
    to.sample_path = from.sample_path.clone();
    to.zones = from.zones.clone();
    to.model_params = from.model_params.clone();
    to.plugin_state = from.plugin_state.clone();
    to.controller_state = from.controller_state.clone();
    to.synth = from.synth.clone();
    to.key_labels = from.key_labels.clone();
}

/// The file text of a preset of `channel`'s generator, named `name`.
pub fn to_text(name: &str, channel: &ChannelDef) -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    out.push('\n');
    let mut line = |key: &str, value: &str| {
        out.push_str(key);
        out.push_str(": ");
        out.push_str(value);
        out.push('\n');
    };
    line("name", &escape(name));
    line("generator", &kind_id(channel.instrument));
    line("engine", &escape(&engine_name(channel.instrument))); // informative
    if !channel.sample_path.is_empty() {
        line("sample", &escape(&channel.sample_path));
    }
    if !channel.plugin_state.is_empty() {
        line("pluginState", &base64_encode(channel.plugin_state.vec()));
    }
    if !channel.controller_state.is_empty() {
        line("controllerState", &base64_encode(&channel.controller_state));
    }
    if !channel.model_params.is_empty() {
        line("modelParams", &float_list(&channel.model_params));
    }
    for z in &channel.zones {
        line(
            "zone",
            &format!(
                "{} {} {} {} {} {} {} {} {} {} {}",
                z.root_key,
                z.low_key,
                z.high_key,
                z.low_velocity,
                z.high_velocity,
                float_token(z.tune),
                float_token(z.gain),
                z.loop_start,
                z.loop_end,
                z.loop_mode,
                escape(&z.path)
            ),
        );
    }
    for (key, label) in &channel.key_labels {
        line("keyLabel", &format!("{key} {}", escape(label)));
    }
    if channel.synth != SynthSettings::default() {
        let mut s = channel.synth.clone();
        let mut w = TokenWriter { out: String::new() };
        synth_fields(&mut w, &mut s);
        line("synth", &w.out);
        let tables: [(&str, [f32; 256]); 4] = [
            ("synthSpectrum", s.spectrum),
            ("synthSpectrumPhase", s.spectrum_phase),
            ("synthSpectrumDecay", s.spectrum_decay),
            ("synthSpectrumTarget", s.spectrum_target),
        ];
        for (key, table) in tables {
            if table.iter().any(|&v| v != 0.0 || v.is_sign_negative()) {
                line(key, &float_list(&table));
            }
        }
    }
    out
}

/// Whether a file starting with `start` (its first bytes are enough) is a generator preset.
pub fn looks_like_preset(start: &str) -> bool {
    start.starts_with(HEADER)
        && (start.len() == HEADER.len()
            || start.as_bytes().get(HEADER.len()) == Some(&b'\n')
            || start.as_bytes().get(HEADER.len()) == Some(&b'\r'))
}

/// `None` when the text is not a generator preset (an effect's or a hosted plugin's `.lynxpreset`, a damaged file).
pub fn from_text(text: &str) -> Option<Preset> {
    if !looks_like_preset(text) {
        return None;
    }
    let mut p = Preset { name: String::new(), kind: InstrumentKind::Synth, sound: ChannelDef::default() };
    let mut have_kind = false;
    for row in text.split('\n').skip(1) {
        let row = row.strip_suffix('\r').unwrap_or(row);
        let Some(colon) = row.find(": ") else { continue };
        let key = &row[..colon];
        let value = &row[colon + 2..];
        let c = &mut p.sound;
        match key {
            "name" => p.name = unescape(value),
            "generator" => {
                let kind = kind_from_id(trim(value))?;
                p.kind = kind;
                have_kind = true;
            }
            "sample" => c.sample_path = unescape(value),
            "pluginState" => *c.plugin_state.edit() = base64_decode(value)?,
            "controllerState" => c.controller_state = base64_decode(value)?,
            "modelParams" => c.model_params = read_floats(value)?,
            "zone" => {
                // 10 numbers, then the path (which may hold spaces)
                let mut at = 0;
                let mut numbers = Vec::new();
                while numbers.len() < 10 {
                    let end = value[at..].find(' ')? + at;
                    numbers.push(&value[at..end]);
                    at = end + 1;
                }
                let mut z = SampleZone::default();
                let int_at = [0, 1, 2, 3, 4, 7, 8, 9];
                let mut v = [0i64; 8];
                for (k, &n) in int_at.iter().enumerate() {
                    v[k] = parse_int(numbers[n])?;
                }
                z.tune = parse_float_token(numbers[5])?;
                z.gain = parse_float_token(numbers[6])?;
                z.root_key = v[0] as i32;
                z.low_key = v[1] as i32;
                z.high_key = v[2] as i32;
                z.low_velocity = v[3] as i32;
                z.high_velocity = v[4] as i32;
                z.loop_start = v[5];
                z.loop_end = v[6];
                z.loop_mode = v[7] as i32;
                z.path = unescape(&value[at..]);
                c.zones.push(z);
            }
            "keyLabel" => {
                let space = value.find(' ')?;
                let key = parse_int(&value[..space])?;
                c.key_labels.insert(key as i32, unescape(&value[space + 1..]));
            }
            "synth" => {
                let mut r = TokenReader { list: tokens(value), at: 0, ok: true };
                synth_fields(&mut r, &mut c.synth);
                if !r.ok || r.at != r.list.len() {
                    return None;
                }
            }
            "synthSpectrum" | "synthSpectrumPhase" | "synthSpectrumDecay" | "synthSpectrumTarget" => {
                let v = read_floats(value)?;
                if v.len() != 256 {
                    return None;
                }
                let table: &mut [f32; 256] = match key {
                    "synthSpectrum" => &mut c.synth.spectrum,
                    "synthSpectrumPhase" => &mut c.synth.spectrum_phase,
                    "synthSpectrumDecay" => &mut c.synth.spectrum_decay,
                    _ => &mut c.synth.spectrum_target,
                };
                table.copy_from_slice(&v);
            }
            _ => {} // (other keys: written by a newer LYNX SHARE; skipped)
        }
    }
    if !have_kind {
        return None;
    }
    p.sound.instrument = p.kind;
    p.sound.name = p.name.clone();
    Some(p)
}

/// The instrument fields of a channel alone (on a default channel of the same kind).
pub fn sound_of(channel: &ChannelDef) -> ChannelDef {
    let mut out = ChannelDef::default();
    out.instrument = channel.instrument;
    copy_sound(channel, &mut out);
    out
}

pub fn same_sound(a: &ChannelDef, b: &ChannelDef) -> bool {
    a.instrument == b.instrument && sound_of(a) == sound_of(b)
}

/// `current` with the preset loaded: the preset's sound, the channel's own settings kept, the channel named after
/// the preset. `None` when the preset is for another generator.
pub fn with_preset(current: &ChannelDef, preset: &Preset) -> Option<ChannelDef> {
    if current.instrument != preset.kind {
        return None;
    }
    let mut out = current.clone();
    copy_sound(&preset.sound, &mut out);
    if !preset.name.is_empty() {
        out.name = preset.name.clone();
    }
    Some(out)
}

/// A new channel of the preset's generator with its sound and name (the mixer insert left to the caller).
pub fn new_channel(preset: &Preset) -> ChannelDef {
    let mut out = ChannelDef::default();
    out.instrument = preset.kind;
    copy_sound(&preset.sound, &mut out);
    out.name = if preset.name.is_empty() { engine_name(preset.kind) } else { preset.name.clone() };
    out
}

/// The file name (without the extension) for a preset name: path separators and reserved characters replaced.
pub fn file_name_for(preset_name: &str) -> String {
    let mut out: String = trim(preset_name)
        .chars()
        .map(|c| {
            if "\\/:*?\"<>|".contains(c) || (c as u32) < 32 {
                '_'
            } else {
                c
            }
        })
        .collect();
    out = trim(&out).to_owned();
    while out.ends_with('.') {
        out.pop();
    }
    // shortcut: cut at a UTF-8 boundary instead of mid-sequence, so a rare >64-byte multibyte name stops one
    // character earlier than the C++ resize (64) would; upgrade if byte-exact names matter.
    while out.len() > 64 {
        out.pop();
    }
    if out.is_empty() { "Preset".to_owned() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_channel() -> ChannelDef {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Directwave;
        c.sample_path = "C:\\Samples\\Piáno \\ new\nline.wav".to_owned();
        let mut bits = 190u32;
        for _ in 0..4099 {
            bits = bits.wrapping_mul(1664525).wrapping_add(1013904223);
            c.plugin_state.push((bits >> 24) as u8);
        }
        c.controller_state = vec![0, 255, 10, 13, 0];
        c.model_params = vec![0.0, -0.0, 1e-45, -3.4e38, 0.1, 1.0 / 3.0, f32::INFINITY, 123456.789, -7.5];
        let mut bits = 7u32;
        for _ in 0..300 {
            bits = bits.wrapping_mul(1664525).wrapping_add(1013904223);
            let mut x = bits;
            if (x >> 23) & 0xff == 0xff {
                x &= !(1 << 30); // (no NaN: NaN != NaN for the comparison)
            }
            c.model_params.push(f32::from_bits(x));
        }
        let mut z = SampleZone::default();
        z.path = "/home/user/My Samples/Körper kick 1.wav".to_owned();
        z.root_key = 36;
        z.low_key = 30;
        z.high_key = 40;
        z.low_velocity = 10;
        z.high_velocity = 120;
        z.tune = -0.37;
        z.gain = 0.71;
        z.loop_start = 1234567890123;
        z.loop_end = 1234567899999;
        z.loop_mode = 2;
        c.zones = vec![z, SampleZone::default()];
        c.key_labels = BTreeMap::from([(36, "Kick \\ big".to_owned()), (38, "Snare\nrim".to_owned()), (127, String::new())]);
        for h in 0..256 {
            c.synth.spectrum[h] = 1.0 / (h + 1) as f32;
            c.synth.spectrum_phase[h] = if h == 3 { -0.0 } else { 0.0 };
            c.synth.spectrum_decay[h] = 0.01 * h as f32;
            c.synth.spectrum_target[h] = if h % 2 == 0 { 0.25 } else { 0.0 };
        }
        c.synth.osc[2].wave = Waveform::Spectral;
        c.synth.lfo[3].amount = 0.3;
        c.synth.lfo[3].sync = true;
        c.synth.lfo[3].seconds_timing = true;
        c.synth.filter_env.shape = 1;
        c.synth.pitch_env.hold = 0.123;
        c.synth.fm = 2.5;
        c.synth.fm_sustain = 0.2;
        c.synth.ring = true;
        c.synth.am = true;
        c.synth.band_gain = [0.5, 1.5, 2.0];
        c
    }

    // tests/GenPreset190fsTests.inc: genpreset190fs_generator_ids_round_trip_and_are_unique
    #[test]
    fn generator_ids_round_trip_and_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for &(kind, id) in IDS {
            assert!(!id.is_empty());
            assert!(seen.insert(id), "{id} twice");
            assert_eq!(kind_from_id(id), Some(kind));
            assert!(!engine_name(kind).is_empty());
        }
        assert_eq!(kind_from_id("no-such-generator"), None);
        assert_eq!(kind_id(InstrumentKind::Dx10), "dx10");
        assert_eq!(kind_id(InstrumentKind::Threeosc), "threeosc");
        assert_eq!(kind_id(InstrumentKind::KeplerExo), "keplerexo");
        assert_eq!(kind_id(InstrumentKind::MidiOut), "midiOut");
        assert_eq!(folder_name(InstrumentKind::Dx10), "Fruity DX10");
        assert_eq!(folder_name(InstrumentKind::Threeosc), "3x Osc");
        assert_eq!(folder_name(InstrumentKind::Synth), "Synth");
        assert_eq!(folder_name(InstrumentKind::Plucked), "Plucked!");
    }

    // tests/GenPreset190fsTests.inc: genpreset190fs_save_is_offered_where_the_window_has_a_preset_box
    #[test]
    fn save_is_offered_where_the_window_has_a_preset_box() {
        for k in [
            InstrumentKind::Threeosc,
            InstrumentKind::Sytrus,
            InstrumentKind::Harmor,
            InstrumentKind::Gms,
            InstrumentKind::Harmless,
            InstrumentKind::Minisynth,
            InstrumentKind::Dx10,
            InstrumentKind::Fruitkick,
            InstrumentKind::Ogun,
            InstrumentKind::Sakura,
            InstrumentKind::Synth,
            InstrumentKind::Simsynth,
            InstrumentKind::Toxic,
            InstrumentKind::Poizone,
            InstrumentKind::Drumsynth,
        ] {
            assert!(can_save(k), "{k:?}");
        }
        for k in [
            InstrumentKind::Sampler,
            InstrumentKind::Plugin,
            InstrumentKind::Layer,
            InstrumentKind::Patcher,
            InstrumentKind::AudioClip,
        ] {
            assert!(!can_save(k), "{k:?}");
        }
        for k in lynx_platform::lynx_banks::kinds_with_banks() {
            assert!(can_save(k), "{k:?}");
        }
    }

    // tests/GenPreset190fsTests.inc: genpreset190fs_every_field_comes_back_bit_identical (the file round trip)
    #[test]
    fn every_field_comes_back_bit_identical() {
        let c = sample_channel();
        let name = "Bell \\ \"FM\"\nnew line ★";
        let text = to_text(name, &c);
        let p = from_text(&text).unwrap();
        assert_eq!(p.kind, c.instrument);
        assert_eq!(p.name, name);
        assert!(same_sound(&p.sound, &c));
        assert_eq!(to_text(name, &with_preset(&c, &p).unwrap()), text);
        assert_eq!(p.sound.model_params, c.model_params);
        assert!(p.sound.synth.spectrum_phase[3].is_sign_negative());
        assert!(p.sound.model_params[1].is_sign_negative());
        assert_eq!(p.sound.zones, c.zones);
        assert_eq!(p.sound.key_labels, c.key_labels);
        assert_eq!(p.sound.plugin_state, c.plugin_state);

        let mut empty = ChannelDef::default();
        empty.instrument = InstrumentKind::Dx10;
        let e = from_text(&to_text("Init", &empty)).unwrap();
        assert!(same_sound(&e.sound, &empty));

        // Windows line ends (a file edited by hand) read the same
        let crlf = text.replace('\n', "\r\n");
        let from_crlf = from_text(&crlf).unwrap();
        assert!(same_sound(&from_crlf.sound, &c));
    }

    // tests/GenPreset190fsTests.inc: genpreset190fs_other_files_are_told_apart
    #[test]
    fn other_files_are_told_apart() {
        let mut c = ChannelDef::default();
        c.instrument = InstrumentKind::Dx10;
        c.plugin_state = vec![9, 8, 7].into();
        let text = to_text("Mine", &c);
        assert!(looks_like_preset(&text) && looks_like_preset(&text[..30]));
        assert!(from_text("").is_none());
        assert!(from_text(&format!("{HEADER}X\nname: a\ngenerator: dx10\n")).is_none());
        assert!(from_text(&format!("{HEADER}\nname: a\n")).is_none());
        assert!(from_text(&format!("{HEADER}\ngenerator: wobble9000\n")).is_none());
        assert!(from_text(&format!("{HEADER}\ngenerator: dx10\nmodelParams: 3f80000\n")).is_none());
        assert!(from_text(&format!("{HEADER}\ngenerator: dx10\npluginState: @@@\n")).is_none());
        assert!(from_text(&format!("{HEADER}\ngenerator: synth\nsynth: 1 2 3\n")).is_none());
        // keys of a newer version are skipped
        let newer = from_text(&(text.clone() + "futureThing: 42\n")).unwrap();
        assert!(same_sound(&newer.sound, &c));
        // a preset of one generator does not load into another
        let p = from_text(&text).unwrap();
        let mut sytrus = ChannelDef::default();
        sytrus.instrument = InstrumentKind::Sytrus;
        assert!(with_preset(&sytrus, &p).is_none());
        assert_eq!(file_name_for("Bass / Lead: \"big\""), "Bass _ Lead_ _big_");
    }

    // tests/GenPreset190fsTests.inc: genpreset190fs_load_is_one_step_and_browser_channel
    #[test]
    fn load_keeps_channel_settings_and_browser_channel() {
        let mut bell = ChannelDef::default();
        bell.instrument = InstrumentKind::Dx10;
        bell.synth.cutoff = 900.0;
        let p = from_text(&to_text("My Bell", &bell)).unwrap();
        let mut current = ChannelDef::default();
        current.instrument = InstrumentKind::Dx10;
        current.volume = 0.31;
        current.pan = -0.4;
        current.mixer_track = 7;
        current.colour = 0xff123456;
        current.misc.pitch_range = 12;
        let loaded = with_preset(&current, &p).unwrap();
        assert!(same_sound(&loaded, &bell));
        assert_eq!(loaded.name, "My Bell");
        assert_eq!((loaded.volume, loaded.pan, loaded.mixer_track), (0.31, -0.4, 7));
        assert_eq!(loaded.colour, 0xff123456);
        assert_eq!(loaded.misc.pitch_range, 12);
        let fresh = new_channel(&p);
        assert_eq!(fresh.instrument, InstrumentKind::Dx10);
        assert_eq!(fresh.name, "My Bell");
        assert!(same_sound(&fresh, &bell));
    }

    #[test]
    fn escapes_and_float_bits_round_trip() {
        for s in ["", "plain", "a\\b", "line\nbreak", "carriage\rreturn", "ünïcode ★"] {
            assert_eq!(unescape(&escape(s)), s);
        }
        for v in [0.0, -0.0, 1.0, -1.5, f32::INFINITY, f32::NEG_INFINITY, f32::MIN_POSITIVE, 123456.789] {
            assert_eq!(parse_float_token(&float_token(v)).unwrap().to_bits(), v.to_bits());
        }
        assert_eq!(parse_float_token("123"), None);
        assert_eq!(parse_int("-12"), Some(-12));
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("1x"), None);
    }

    #[test]
    fn base64_round_trips_and_rejects_garbage() {
        for data in [&[][..], &[0][..], &[1, 2][..], &[1, 2, 3][..], &[0, 255, 10, 13, 0][..]] {
            assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
        }
        assert_eq!(base64_decode("AA"), Some(vec![0]));
        assert_eq!(base64_decode("!!"), None);
        assert_eq!(base64_decode("A A="), Some(vec![0]));
    }
}
