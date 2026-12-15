//! SFZ instruments read into a LYNX SoundFont font: the `sf::Font` conversion of `core/Sfz.cpp`
//! (`loadText` / `loadFile` / `decodeWavFile`, round 167o) on top of the pure text parser in
//! [`crate::sfz`] and the `sf` model of `core/SoundFont.h` (`Font` / `Preset` / `Region` /
//! `Envelope`, plus `Font::findPreset` from `core/SoundFont.cpp`). File access and audio decoding
//! go through [`Hooks`] callbacks, as `sfz::scan_file` takes a text reader: WAV files are decoded
//! by the host's `decode_wav` (the C++ uses its own WAV reader, kept here as [`decode_wav_bytes`]),
//! every other format by the installed `decode` callback, in that order.
//!
//! Malformed input never panics. Tests are the model half of `tests/Issues167oTests.inc`
//! (`issue22_sfz_loads_and_plays_at_the_regions_pitch` and friends; the playback itself is the
//! SoundFont voice engine, which stays in the dsp/instrument crates).

use std::collections::{BTreeMap, BTreeSet};

use crate::sfz::{note_number, parse, ParsedRegion};

/// `sf::Envelope` (`core/SoundFont.h`): seconds; `keynum_to_hold` / `keynum_to_decay` are
/// timecents per key (≠ 0: hold / decay kept in timecents). SFZ regions never set the keynum fields.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Envelope {
    pub delay: f32,
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    /// ampEnv: gain 0…1; modEnv: level 0…1
    pub sustain: f32,
    pub release: f32,
    pub keynum_to_hold: f32,
    pub keynum_to_decay: f32,
}

/// `sf::LoopMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    None,
    Continuous,
    UntilRelease,
}

/// `sf::Region`: one merged zone of a preset, samples in frames of [`Font::samples`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub lo_key: u8,
    pub hi_key: u8,
    pub lo_vel: u8,
    pub hi_vel: u8,
    pub loop_mode: LoopMode,
    pub exclusive_class: u32,
    pub start: u32,
    pub end: u32,
    pub loop_start: u32,
    pub loop_end: u32, // exclusive
    pub sample_rate: u32,
    pub root_key: i32,
    pub key_track: i32, // cents per key
    pub transpose: i32, // semitones
    pub tune: i32,      // cents
    pub attenuation: f32, // centibels (0…1440 in SF2; SFZ computes −db/0.04, unclamped)
    pub pan: f32,         // −0.5…0.5
    pub amp_env: Envelope,
    pub mod_env: Envelope,
    pub filter_fc: i32, // absolute cents
    pub filter_q: i32,  // centibels
    pub mod_env_to_pitch: i32,
    pub mod_env_to_filter_fc: i32,
    pub mod_lfo_to_filter_fc: i32,
    pub mod_lfo_to_volume: i32,
    pub delay_mod_lfo: f32, // seconds
    pub delay_vib_lfo: f32,
    pub freq_mod_lfo: i32, // absolute cents (8.176 Hz · 2^(c/1200))
    pub freq_vib_lfo: i32,
    pub mod_lfo_to_pitch: i32,
    pub vib_lfo_to_pitch: i32,
    pub chorus_send: f32, // 0…1
    pub reverb_send: f32, // 0…1

    // SFZ-only fields of `sf::Region` (round 167o); `sfz` is false for SoundFont regions.
    pub sfz: bool,
    pub one_shot: bool,
    pub release_trigger: bool,
    /// `off_mode`: fast (true, a few ms) or normal (the release)
    pub off_fast: bool,
    pub group: i32,
    pub off_by: i32,
    /// round robin: plays on the `seq_position`-th of every `seq_length` matching notes
    pub seq_length: i32,
    pub seq_position: i32,
    /// random: plays when the note's random number is in [lo_rand, hi_rand)
    pub lo_rand: f32,
    pub hi_rand: f32,
    /// `sw_last`: plays only while that key switch is the last one pressed (−1: none)
    pub switch_last: i32,
    /// `amp_veltrack` (0…1): gain = 1 − t + t · (velocity / 127)²
    pub amp_vel_track: f32,
}

impl Default for Region {
    fn default() -> Self {
        Region {
            lo_key: 0,
            hi_key: 127,
            lo_vel: 0,
            hi_vel: 127,
            loop_mode: LoopMode::None,
            exclusive_class: 0,
            start: 0,
            end: 0,
            loop_start: 0,
            loop_end: 0,
            sample_rate: 44100,
            root_key: 60,
            key_track: 100,
            transpose: 0,
            tune: 0,
            attenuation: 0.0,
            pan: 0.0,
            amp_env: Envelope::default(),
            mod_env: Envelope::default(),
            filter_fc: 13500,
            filter_q: 0,
            mod_env_to_pitch: 0,
            mod_env_to_filter_fc: 0,
            mod_lfo_to_filter_fc: 0,
            mod_lfo_to_volume: 0,
            delay_mod_lfo: 0.0,
            delay_vib_lfo: 0.0,
            freq_mod_lfo: 0,
            freq_vib_lfo: 0,
            mod_lfo_to_pitch: 0,
            vib_lfo_to_pitch: 0,
            chorus_send: 0.0,
            reverb_send: 0.0,
            sfz: false,
            one_shot: false,
            release_trigger: false,
            off_fast: true,
            group: 0,
            off_by: 0,
            seq_length: 1,
            seq_position: 1,
            lo_rand: 0.0,
            hi_rand: 1.0,
            switch_last: -1,
            amp_vel_track: 1.0,
        }
    }
}

/// `sf::Preset`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preset {
    pub name: String,
    pub bank: i32,
    pub program: i32,
    pub regions: Vec<Region>,
}

/// `sf::Font`: an SFZ file becomes a one-preset font named after the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub path: String,
    pub name: String, // the file's INAM (or the file name)
    /// an SFZ's key switch range (`sw_lokey` / `sw_hikey` / `sw_default`)
    pub switch_lo: i32,
    pub switch_hi: i32,
    pub switch_default: i32,
    /// sorted by bank, then program (for SF2; SFZ has the one preset)
    pub presets: Vec<Preset>,
    /// all samples, mono, plus 8 frames of silence after each channel block (interpolation)
    pub samples: Vec<i16>,
}

impl Default for Font {
    fn default() -> Self {
        // `switchLo/Hi/Default = -1` in the C++ (no key switch range yet)
        Font {
            path: String::new(),
            name: String::new(),
            switch_lo: -1,
            switch_hi: -1,
            switch_default: -1,
            presets: Vec::new(),
            samples: Vec::new(),
        }
    }
}

impl Font {
    /// `Font::findPreset` (`core/SoundFont.cpp`): the preset with that bank and program, else the
    /// nearest usable one (a drum kit asked for: any kit; otherwise the same program in bank 0,
    /// then the first); −1 when the font has none.
    pub fn find_preset(&self, bank: i32, program: i32) -> i32 {
        if self.presets.is_empty() {
            return -1;
        }
        for (i, p) in self.presets.iter().enumerate() {
            if p.bank == bank && p.program == program {
                return i as i32;
            }
        }
        // a drum kit asked for: any kit; otherwise the same program in the GM bank
        for (i, p) in self.presets.iter().enumerate() {
            let usable = if bank == 128 { p.bank == 128 } else { p.bank == 0 && p.program == program };
            if usable {
                return i as i32;
            }
        }
        0
    }
}

/// `sfz::Audio`: a decoded sample file — channels of floats, its rate, the loop in its `smpl`
/// chunk (−1: none).
#[derive(Clone, Debug, PartialEq)]
pub struct Audio {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: f64,
    pub loop_start: i64, // [start, end)
    pub loop_end: i64,
}

impl Default for Audio {
    fn default() -> Self {
        Audio { channels: Vec::new(), sample_rate: 44100.0, loop_start: -1, loop_end: -1 }
    }
}

/// `sfz::Report`: what a load did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoadReport {
    pub regions: i32,
    pub samples_loaded: i32,
    pub samples_missing: i32,
    pub unknown_opcodes: i32,
    /// sample paths that could not be read
    pub missing: Vec<String>,
}

/// The host callbacks of `loadText` / `loadFile` (`Decoder`, `readText`, `fs::exists`,
/// `existingPathIgnoringCase`). Missing/unreadable is `false` / `None`, never an error value.
pub struct Hooks<'a> {
    /// `decodeWavFile` on a path: WAV by the app's own reader, keeping the `smpl` loop.
    pub decode_wav: &'a dyn Fn(&str, &mut Audio) -> bool,
    /// The decoder for every other format, tried when `decode_wav` fails (`setDecoder`); the
    /// no-op default is the C++'s unset decoder.
    pub decode: &'a dyn Fn(&str, &mut Audio) -> bool,
    /// `fs::exists`
    pub path_exists: &'a dyn Fn(&str) -> bool,
    /// `existingPathIgnoringCase`: the path with its letter case as on disk, or unchanged.
    pub resolve_existing: &'a dyn Fn(&str) -> String,
    /// `readText` for `#include`s (the path is already joined onto the SFZ's folder).
    pub read_include: &'a dyn Fn(&str) -> Option<String>,
}

fn no_decode(_: &str, _: &mut Audio) -> bool { false }
fn no_exists(_: &str) -> bool { false }
fn path_exists(path: &str) -> bool { std::path::Path::new(path).exists() }
fn resolve_case(path: &str) -> String { crate::samplerimport::existing_path_ignoring_case(path) }
fn identity(path: &str) -> String { path.to_string() }
fn no_text(_: &str) -> Option<String> { None }

impl<'a> Hooks<'a> {
    /// Only `decode_wav` given; no other decoder, nothing exists, paths unchanged, no includes.
    pub fn new(decode_wav: &'a dyn Fn(&str, &mut Audio) -> bool) -> Self {
        Hooks {
            decode_wav,
            decode: &no_decode,
            path_exists: &no_exists,
            resolve_existing: &identity,
            read_include: &no_text,
        }
    }

    /// The C++'s real-filesystem defaults except the decoders: real `exists`, real case
    /// resolution, `read_include` over `read_text`. The caller supplies `decode_wav` (for the
    /// app's WAV reader, [`decode_wav_file`] over its byte reader) and any other decoder — a
    /// `Hooks` literal, as in `sfz::scan_file`:
    /// `Hooks { decode_wav: &|p, o| decode_wav_file(p, &read_bytes, o), ..Hooks::file_defaults(&read_text) }`
    /// — except that `read_include` there is `read_text` itself, so pass it straight in.
    pub fn file_defaults(read_text: &'a dyn Fn(&str) -> Option<String>) -> Self {
        Hooks {
            decode_wav: &no_decode,
            decode: &no_decode,
            path_exists: &path_exists,
            resolve_existing: &resolve_case,
            read_include: read_text,
        }
    }
}

/// `toFloat` (`core/Sfz.cpp`): `std::stof`'s leading parse; the fallback when nothing parses.
pub fn to_float(s: &str, fallback: f32) -> f32 {
    match parse_leading_float(s) {
        Some(v) => v,
        None => fallback,
    }
}

/// `toInt` (`core/Sfz.cpp`): `std::stol`'s leading parse; the fallback when nothing parses.
pub fn to_int(s: &str, fallback: i32) -> i32 {
    match parse_leading_int(s) {
        Some(v) => v,
        None => fallback,
    }
}

fn parse_leading_float(s: &str) -> Option<f32> {
    // std::stof skips leading whitespace, then takes the longest valid numeric prefix
    // (sign, digits, '.', exponent); "inf"/"nan" spellings parse too and are kept like the C++.
    let t = s.trim_start_matches(|c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0b' || c == '\x0c');
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    let body = lower.strip_prefix(['+', '-']).unwrap_or(&lower);
    if body.starts_with("inf") {
        return Some(if lower.starts_with('-') { f32::NEG_INFINITY } else { f32::INFINITY });
    }
    if body.starts_with("nan") {
        return Some(f32::NAN);
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    if bytes[i] == b'+' || bytes[i] == b'-' {
        i += 1;
    }
    let mut digits = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    t[..i].parse::<f32>().ok()
}

fn parse_leading_int(s: &str) -> Option<i32> {
    let t = s.trim_start_matches(|c: char| c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\x0b' || c == '\x0c');
    let bytes = t.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return None;
    }
    // std::stol clamps an out-of-range value instead of failing; the cast to int then truncates.
    // Rust's parser overflows to an error, so clamp through i64 first.
    match t[..i].parse::<i64>() {
        Ok(v) => Some(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32),
        Err(_) => Some(if t.starts_with('-') { i32::MIN } else { i32::MAX }),
    }
}

/// `absCents` (`core/Sfz.cpp`): Hz → absolute cents, `lround(1200 · log2(max(1, hz) / 8.176))`.
pub fn abs_cents(hz: f32) -> i32 {
    lround_i32(1200.0 * (f64::max(1.0, hz as f64) / 8.176).log2())
}

/// `std::lround` on a double: halfway cases away from zero (Rust's `round`).
fn lround_i32(v: f64) -> i32 {
    v.round() as i32
}

/// `std::lround` on a float, as `(int) std::lround(v)`.
fn lround_f(v: f32) -> i32 {
    v.round() as i32
}

fn lower(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_uppercase() { b - b'A' + b'a' } else { b } as char).collect()
}

/// `std::filesystem::path::operator/`: an absolute second path replaces the first.
fn join_path(folder: &str, name: &str) -> String {
    if name.starts_with('/') || name.starts_with('\\') {
        return name.to_string();
    }
    if folder.is_empty() {
        return name.to_string();
    }
    let last = folder.chars().last().unwrap();
    if last == '/' || last == '\\' {
        format!("{folder}{name}")
    } else {
        format!("{folder}/{name}")
    }
}

fn parent_path(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[..i],
        None => "",
    }
}

fn stem_of(path: &str) -> String {
    let file = match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    };
    match file.rfind('.') {
        Some(0) | None => file.to_string(),
        Some(i) => file[..i].to_string(),
    }
}

/// `decodeWavFile` on bytes already read (`audioedit::decodeWav`, keeping the `smpl` loop):
/// false when the bytes are not a WAV or hold no frames (`doc.audio.empty()`).
pub fn decode_wav_bytes(data: &[u8], out: &mut Audio) -> bool {
    let mut doc = lynx_engine::audio_edit::Document::new();
    if !lynx_engine::audio_edit::decode_wav(data, &mut doc) || doc.audio.empty() {
        return false;
    }
    out.channels = std::mem::take(&mut doc.audio.channels);
    out.sample_rate = doc.audio.sample_rate;
    out.loop_start = if doc.has_loop() { doc.loop_start } else { -1 };
    out.loop_end = if doc.has_loop() { doc.loop_end } else { -1 };
    true
}

/// `decodeWavFile`: read the file through `read_file` (`None` = unreadable), then
/// [`decode_wav_bytes`].
pub fn decode_wav_file(path: &str, read_file: &dyn Fn(&str) -> Option<Vec<u8>>, out: &mut Audio) -> bool {
    let Some(bytes) = read_file(path) else { return false };
    decode_wav_bytes(&bytes, out)
}

/// One loaded sample file, into the font's sample pool (`Loaded` in `loadText`).
struct Loaded {
    starts: Vec<u32>, // per channel, into font.samples
    frames: i64,
    rate: f64,
    loop_start: i64,
    loop_end: i64,
    ok: bool,
}

/// `loadText`: read an .sfz (text already read) into a font with one preset named `name`;
/// `Err` says why when there is no playable region. `folder` is where relative sample paths start.
pub fn load_text(
    text: &str,
    folder: &str,
    name: &str,
    hooks: &Hooks,
    report: &mut LoadReport,
) -> Result<Font, String> {
    let read_include = |file: &str| -> Option<String> {
        let joined = join_path(folder, &file.replace('\\', "/"));
        (hooks.read_include)(&joined).or_else(|| (hooks.read_include)(&(hooks.resolve_existing)(&joined)))
    };
    let parsed = parse(text, Some(&read_include));

    let mut font = Font { name: name.to_string(), ..Font::default() };
    let mut preset = Preset { name: name.to_string(), ..Preset::default() };

    let mut cache: BTreeMap<String, Loaded> = BTreeMap::new();
    // The C++'s `load` lambda, holding font.samples / report by mutable capture.
    fn load<'c, 'h>(
        cache: &'c mut BTreeMap<String, Loaded>,
        font: &mut Font,
        report: &mut LoadReport,
        hooks: &Hooks<'h>,
        path: &str,
    ) -> &'c Loaded {
        if cache.contains_key(path) {
            return cache.get(path).expect("checked above");
        }
        let mut l = Loaded { starts: Vec::new(), frames: 0, rate: 44100.0, loop_start: -1, loop_end: -1, ok: false };
        let mut audio = Audio::default();
        // WAV by LYNX's own reader (it keeps the smpl loop), the other formats by the app's decoder
        let mut ok = (hooks.decode_wav)(path, &mut audio);
        if !ok {
            ok = (hooks.decode)(path, &mut audio);
        }
        if ok && !audio.channels.is_empty() && !audio.channels[0].is_empty() {
            l.frames = audio.channels[0].len() as i64;
            l.rate = if audio.sample_rate > 0.0 { audio.sample_rate } else { 44100.0 };
            l.loop_start = audio.loop_start;
            l.loop_end = audio.loop_end;
            let channels = audio.channels.len().min(2);
            for ch in 0..channels {
                l.starts.push(font.samples.len() as u32);
                for &x in &audio.channels[ch] {
                    font.samples.push(lround_f(x.clamp(-1.0, 1.0) * 32767.0) as i16);
                }
                font.samples.extend(std::iter::repeat_n(0, 8)); // (interpolation reads past the end)
            }
            l.ok = true;
            report.samples_loaded += 1;
        } else {
            report.samples_missing += 1;
            report.missing.push(path.to_string());
        }
        cache.entry(path.to_string()).or_insert(l)
    }

    // The opcodes `loadText` understands; anything else (not `__`-prefixed) counts once per name.
    const KNOWN: &[&str] = &[
        "sample", "lokey", "hikey", "key", "lovel", "hivel", "pitch_keycenter", "pitch_keytrack", "transpose", "tune",
        "pitch", "volume", "gain", "amplitude", "pan", "offset", "end", "loop_mode", "loopmode", "loop_start", "loop_end",
        "loopstart", "loopend", "ampeg_delay", "ampeg_attack", "ampeg_hold", "ampeg_decay", "ampeg_sustain", "ampeg_release",
        "amp_veltrack", "fil_type", "filtype", "cutoff", "resonance", "fileg_delay", "fileg_attack", "fileg_hold", "fileg_decay",
        "fileg_sustain", "fileg_release", "fileg_depth", "pitcheg_delay", "pitcheg_attack", "pitcheg_hold", "pitcheg_decay",
        "pitcheg_sustain", "pitcheg_release", "pitcheg_depth", "amplfo_delay", "amplfo_freq", "amplfo_depth", "fillfo_delay",
        "fillfo_freq", "fillfo_depth", "pitchlfo_delay", "pitchlfo_freq", "pitchlfo_depth", "group", "off_by", "off_mode",
        "seq_length", "seq_position", "lorand", "hirand", "trigger", "sw_lokey", "sw_hikey", "sw_last", "sw_default", "delay",
    ];
    let mut counted: BTreeSet<String> = BTreeSet::new();

    for pr in &parsed.regions {
        for (k, _) in &pr.opcodes {
            if !k.starts_with("__") && !KNOWN.contains(&k.as_str()) && !counted.contains(k) {
                counted.insert(k.clone());
                report.unknown_opcodes += 1;
            }
        }

        let note_offset = to_int(&pr.get("__note_offset", "0"), 0) + 12 * to_int(&pr.get("__octave_offset", "0"), 0);
        let note = |opcode: &str, fallback: i32, pr: &ParsedRegion| -> i32 {
            let v = pr.get(opcode, "");
            if v.is_empty() {
                return fallback;
            }
            let n = note_number(&v);
            if n < 0 { fallback } else { n + note_offset }
        };
        let num = |opcode: &str, fallback: f32, pr: &ParsedRegion| -> f32 { to_float(&pr.get(opcode, ""), fallback) };

        // key switches: the range and default are the instrument's
        let sw_lo = note("sw_lokey", -1, pr);
        if sw_lo >= 0 && font.switch_lo < 0 {
            font.switch_lo = sw_lo;
            font.switch_hi = sw_lo.max(note("sw_hikey", sw_lo, pr));
        }
        let sw_default = note("sw_default", -1, pr);
        if sw_default >= 0 && font.switch_default < 0 {
            font.switch_default = sw_default;
        }

        let sample_path = pr.get("sample", "");
        if sample_path.is_empty() || sample_path.starts_with('*') {
            continue; // (generated waves: not played)
        }
        let sample_path = pr.get("__default_path", "") + &sample_path;
        let sample_path = sample_path.replace('\\', "/");
        let mut full = join_path(folder, &sample_path);
        if !(hooks.path_exists)(&full) {
            full = (hooks.resolve_existing)(&full);
        }
        let sample = load(&mut cache, &mut font, report, hooks, &full);
        if !sample.ok {
            continue;
        }
        // Copy what the region needs out of the cache entry before borrowing `font` again.
        let (starts, frames, rate, sample_loop_start, sample_loop_end) =
            (sample.starts.clone(), sample.frames, sample.rate, sample.loop_start, sample.loop_end);

        let mut r = Region::default();
        r.sfz = true;
        let mut lo_key = note("lokey", 0, pr);
        let mut hi_key = note("hikey", 127, pr);
        let mut center = note("pitch_keycenter", 60, pr);
        let k = note("key", -1, pr);
        if k >= 0 {
            lo_key = k;
            hi_key = k;
            center = note("pitch_keycenter", k, pr);
        }
        r.lo_key = lo_key.clamp(0, 127) as u8;
        r.hi_key = hi_key.clamp(0, 127) as u8;
        r.lo_vel = (num("lovel", 1.0, pr) as i32).clamp(0, 127) as u8;
        r.hi_vel = (num("hivel", 127.0, pr) as i32).clamp(0, 127) as u8;
        if r.lo_key > r.hi_key || r.lo_vel > r.hi_vel {
            continue;
        }
        r.root_key = center.clamp(0, 127);
        r.key_track = num("pitch_keytrack", 100.0, pr) as i32;
        r.transpose = num("transpose", 0.0, pr) as i32;
        r.tune = lround_f(num("tune", num("pitch", 0.0, pr), pr));
        let mut db = num("volume", 0.0, pr) + num("gain", 0.0, pr);
        let amplitude = num("amplitude", 100.0, pr);
        if amplitude > 0.0 && amplitude != 100.0 {
            db += 20.0 * (amplitude / 100.0).log10();
        }
        r.attenuation = -db / 0.04; // (the engine's EMU scaling: −0.04 · attenuation dB)
        r.sample_rate = lround_i32(rate) as u32;

        // sample points, in frames of the file
        let offset = (num("offset", 0.0, pr) as i64).clamp(0, (frames - 1).max(0));
        let mut end_frame = frames;
        let end_op = pr.get("end", "");
        if !end_op.is_empty() {
            end_frame = (to_float(&end_op, frames as f32) as i64 + 1).clamp(0, frames); // (inclusive in SFZ)
        }
        if end_frame <= offset {
            continue;
        }
        let mut mode = lower(&pr.get("loop_mode", &pr.get("loopmode", "")));
        let loop_start_default = num("loopstart", sample_loop_start as f32, pr);
        let mut loop_start = num("loop_start", loop_start_default, pr) as i64;
        let mut loop_end = if pr.get("loop_end", "").is_empty() && pr.get("loopend", "").is_empty() {
            sample_loop_end
        } else {
            num("loop_end", num("loopend", 0.0, pr), pr) as i64 + 1
        };
        if mode.is_empty() {
            mode = if sample_loop_start >= 0 && sample_loop_end > sample_loop_start {
                "loop_continuous".to_string()
            } else {
                "no_loop".to_string()
            };
        }
        if (mode == "loop_continuous" || mode == "loop_sustain") && (loop_start < 0 || loop_end <= loop_start) {
            loop_start = offset;
            loop_end = end_frame;
        }
        loop_start = loop_start.clamp(0, end_frame);
        loop_end = loop_end.clamp(loop_start, end_frame);
        r.loop_mode = if mode == "loop_continuous" && loop_end > loop_start {
            LoopMode::Continuous
        } else if mode == "loop_sustain" && loop_end > loop_start {
            LoopMode::UntilRelease
        } else {
            LoopMode::None
        };
        r.one_shot = mode == "one_shot";

        // amplitude envelope (seconds; sustain %), the region's start delay on top
        r.amp_env.delay = num("ampeg_delay", 0.0, pr) + num("delay", 0.0, pr);
        r.amp_env.attack = num("ampeg_attack", 0.0, pr);
        r.amp_env.hold = num("ampeg_hold", 0.0, pr);
        r.amp_env.decay = num("ampeg_decay", 0.0, pr);
        r.amp_env.sustain = (num("ampeg_sustain", 100.0, pr) / 100.0).clamp(0.0, 1.0);
        r.amp_env.release = 0.001f32.max(num("ampeg_release", 0.001, pr));
        r.amp_vel_track = num("amp_veltrack", 100.0, pr) / 100.0;

        // filter: the low-pass types (others: no filter)
        let fil_type = lower(&pr.get("fil_type", &pr.get("filtype", "lpf_2p")));
        if !pr.get("cutoff", "").is_empty() && fil_type.starts_with("lpf") {
            r.filter_fc = abs_cents(num("cutoff", 20000.0, pr)).clamp(1500, 13500);
            r.filter_q = lround_f(num("resonance", 0.0, pr).clamp(0.0, 40.0) * 10.0);
        }
        // one modulation envelope: the filter's, else the pitch's
        let env_of = |p: &str, pr: &ParsedRegion| -> Envelope {
            let mut e = Envelope::default();
            e.delay = num(&format!("{p}_delay"), 0.0, pr);
            e.attack = num(&format!("{p}_attack"), 0.0, pr);
            e.hold = num(&format!("{p}_hold"), 0.0, pr);
            e.decay = num(&format!("{p}_decay"), 0.0, pr);
            e.sustain = (num(&format!("{p}_sustain"), 0.0, pr) / 100.0).clamp(0.0, 1.0);
            e.release = num(&format!("{p}_release"), 0.0, pr);
            e
        };
        if !pr.get("fileg_depth", "").is_empty() {
            r.mod_env = env_of("fileg", pr);
            r.mod_env_to_filter_fc = num("fileg_depth", 0.0, pr) as i32;
        } else if !pr.get("pitcheg_depth", "").is_empty() {
            r.mod_env = env_of("pitcheg", pr);
            r.mod_env_to_pitch = num("pitcheg_depth", 0.0, pr) as i32;
        }
        // LFOs: amplitude and filter share the modulation LFO, pitch has the vibrato LFO
        if !pr.get("amplfo_freq", "").is_empty() || !pr.get("fillfo_freq", "").is_empty() {
            let amp = !pr.get("amplfo_freq", "").is_empty();
            r.freq_mod_lfo = abs_cents(num(if amp { "amplfo_freq" } else { "fillfo_freq" }, 5.0, pr));
            r.delay_mod_lfo = num(if amp { "amplfo_delay" } else { "fillfo_delay" }, 0.0, pr);
            r.mod_lfo_to_volume = lround_f(-10.0 * num("amplfo_depth", 0.0, pr));
            r.mod_lfo_to_filter_fc = num("fillfo_depth", 0.0, pr) as i32;
        }
        if !pr.get("pitchlfo_freq", "").is_empty() {
            r.freq_vib_lfo = abs_cents(num("pitchlfo_freq", 5.0, pr));
            r.delay_vib_lfo = num("pitchlfo_delay", 0.0, pr);
            r.vib_lfo_to_pitch = num("pitchlfo_depth", 0.0, pr) as i32;
        }

        // groups, round robin, random, triggers, key switches
        r.group = num("group", 0.0, pr) as i32;
        r.off_by = num("off_by", 0.0, pr) as i32;
        r.off_fast = lower(&pr.get("off_mode", "fast")) != "normal";
        r.seq_length = (num("seq_length", 1.0, pr) as i32).max(1);
        r.seq_position = (num("seq_position", 1.0, pr) as i32).clamp(1, r.seq_length);
        r.lo_rand = num("lorand", 0.0, pr);
        r.hi_rand = num("hirand", 1.0, pr);
        r.release_trigger = lower(&pr.get("trigger", "attack")) == "release";
        r.switch_last = note("sw_last", -1, pr);

        // one region per channel of the sample (a stereo file: left and right, panned like an SF2 stereo pair, 3 dB
        // down so the pair plays at the file's level)
        let pan = (num("pan", 0.0, pr)).clamp(-100.0, 100.0) / 200.0;
        let channels = starts.len();
        for (ch, &base) in starts.iter().enumerate() {
            let mut c = r;
            let base = base as i64;
            c.start = (base + offset) as u32;
            c.end = (base + end_frame) as u32;
            c.loop_start = (base + loop_start) as u32;
            c.loop_end = (base + loop_end) as u32;
            if channels == 2 {
                c.pan = ((if ch == 0 { -0.5f32 } else { 0.5f32 }) + pan).clamp(-0.5, 0.5);
                c.attenuation += 3.0103 / 0.04;
            } else {
                c.pan = pan;
            }
            preset.regions.push(c);
            report.regions += 1;
        }
    }

    if preset.regions.is_empty() {
        return Err(if report.samples_missing > 0 {
            "its samples were not found".to_string()
        } else {
            "no playable region".to_string()
        });
    }
    font.presets.push(preset);
    Ok(font)
}

/// `loadFile`: read the .sfz through `read_text` (`None` = unreadable, "file not found"), then
/// [`load_text`] from its folder, its stem as the name; the font's `path` is the file's path.
pub fn load_file(
    path: &str,
    read_text: &dyn Fn(&str) -> Option<String>,
    hooks: &Hooks,
    report: &mut LoadReport,
) -> Result<Font, String> {
    let Some(text) = read_text(path) else {
        return Err("file not found".to_string());
    };
    let mut font = load_text(&text, parent_path(path), &stem_of(path), hooks, report)?;
    font.path = path.to_string();
    Ok(font)
}

// --- the font library (`FontHandle` / `FontLibrary`, `core/SoundFont.cpp`) -------------------------------------------
//
// One font file being loaded or loaded: the audio thread only reads `font()` (None until ready).
// The process-wide cache holds one handle per path+stamp, shared by every channel playing it,
// kept while used (weakly, as the C++'s `weak_ptr` cache). The loader and the file stamp are
// host callbacks: the C++ loads with `loadFontFile` on a background thread; here the host
// supplies the loader (`sfz_font_loader` builds the SFZ one) and `file_stamp`.

struct HandleInner {
    path: String,
    font: std::sync::Mutex<Option<std::sync::Arc<Font>>>,
    error: std::sync::Mutex<String>,
    done: std::sync::atomic::AtomicBool,
}

/// `sf::FontHandle`: a font file being loaded or loaded, shared by cloning.
#[derive(Clone)]
pub struct FontHandle {
    inner: std::sync::Arc<HandleInner>,
}

impl FontHandle {
    pub fn new(path: &str) -> Self {
        FontHandle {
            inner: std::sync::Arc::new(HandleInner {
                path: path.to_string(),
                font: std::sync::Mutex::new(None),
                error: std::sync::Mutex::new(String::new()),
                done: std::sync::atomic::AtomicBool::new(false),
            }),
        }
    }

    /// The loaded font, once ready (`ready` in the C++).
    pub fn font(&self) -> Option<std::sync::Arc<Font>> {
        self.inner.font.lock().unwrap().clone()
    }

    pub fn finished(&self) -> bool {
        self.inner.done.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn file_path(&self) -> &str {
        &self.inner.path
    }

    pub fn error(&self) -> String {
        self.inner.error.lock().unwrap().clone()
    }

    /// Blocks until the load finished (export / tests), at most `timeout_ms`.
    pub fn wait(&self, timeout_ms: i64) -> bool {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms.max(0) as u64);
        while !self.finished() {
            if std::time::Instant::now() > until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        true
    }

    fn finish(&self, font: Option<Font>, err: String) {
        *self.inner.error.lock().unwrap() = err;
        *self.inner.font.lock().unwrap() = font.map(std::sync::Arc::new);
        self.inner.done.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// `fileStamp` (`core/SoundFont.cpp`): `"missing"`, else `"<size>:<mtime>"`. Only equality is
/// ever tested, so the mtime unit (the C++ file clock's count) need not match.
pub fn file_stamp(path: &str) -> String {
    let Ok(meta) = std::fs::metadata(path) else { return "missing".to_string() };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| (d.as_secs() as i128) * 1_000_000_000 + d.subsec_nanos() as i128)
        .unwrap_or(0);
    format!("{}:{}", meta.len(), mtime)
}

/// Builds the `FontLibrary` loader for SFZ files: `loadFile` with a WAV byte reader, a text
/// reader and the installed (non-WAV) decoder, all arc-held so the loader can run on the
/// library's background thread. The stamp is the host's [`file_stamp`] (real files).
pub fn sfz_font_loader(
    read_text: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    read_bytes: std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>,
    decode: std::sync::Arc<dyn Fn(&str, &mut Audio) -> bool + Send + Sync>,
) -> std::sync::Arc<dyn Fn(&str) -> Result<Font, String> + Send + Sync> {
    std::sync::Arc::new(move |path: &str| {
        let read_bytes = &read_bytes;
        let hooks = Hooks {
            decode_wav: &|p: &str, out: &mut Audio| decode_wav_file(p, &|q: &str| read_bytes(q), out),
            decode: &|p: &str, out: &mut Audio| decode(p, out),
            path_exists: &path_exists,
            resolve_existing: &resolve_case,
            read_include: &|p: &str| read_text(p),
        };
        let mut report = LoadReport::default();
        load_file(path, &|p: &str| read_text(p), &hooks, &mut report)
    })
}

/// `sf::FontLibrary`: one load per path+stamp, shared by every channel playing it, kept while
/// used. `loader` is the C++'s `loadFontFile`; `stamp` is `fileStamp`.
pub struct FontLibrary {
    cache: std::sync::Mutex<Vec<(String, std::sync::Weak<HandleInner>)>>,
    listener: std::sync::Arc<std::sync::Mutex<Option<std::sync::Arc<dyn Fn(&str) + Send + Sync>>>>,
    loader: std::sync::Arc<dyn Fn(&str) -> Result<Font, String> + Send + Sync>,
    stamp: std::sync::Arc<dyn Fn(&str) -> String + Send + Sync>,
}

impl FontLibrary {
    pub fn new(
        loader: std::sync::Arc<dyn Fn(&str) -> Result<Font, String> + Send + Sync>,
        stamp: std::sync::Arc<dyn Fn(&str) -> String + Send + Sync>,
    ) -> Self {
        FontLibrary {
            cache: std::sync::Mutex::new(Vec::new()),
            listener: std::sync::Arc::new(std::sync::Mutex::new(None)),
            loader,
            stamp,
        }
    }

    /// Called (on the loader thread, or the `get_now` caller) after each load finishes, e.g. to
    /// refresh an open editor. `None` clears it (the C++'s empty `std::function`).
    pub fn set_listener(&self, listener: Option<std::sync::Arc<dyn Fn(&str) + Send + Sync>>) {
        *self.listener.lock().unwrap() = listener;
    }

    /// The handle for a file; starts its load on a background thread the first time (or when the
    /// file changed). An empty path loads on the calling thread, as in the C++.
    pub fn get(&self, path: &str) -> FontHandle {
        self.obtain(path, false)
    }

    /// The same, loading on the calling thread (tests, command-line renders). On a cache hit it
    /// waits for the in-flight load, as the C++ does.
    pub fn get_now(&self, path: &str) -> FontHandle {
        self.obtain(path, true)
    }

    fn obtain(&self, path: &str, now: bool) -> FontHandle {
        let key = format!("{}|{}", path, (self.stamp)(path));
        let handle;
        {
            let mut cache = self.cache.lock().unwrap();
            cache.retain(|e| e.1.upgrade().is_some());
            for (k, weak) in cache.iter() {
                if *k == key {
                    if let Some(inner) = weak.upgrade() {
                        let h = FontHandle { inner };
                        if now {
                            h.wait(60_000);
                        }
                        return h;
                    }
                }
            }
            handle = FontHandle::new(path);
            cache.push((key, std::sync::Arc::downgrade(&handle.inner)));
        }
        let loader = self.loader.clone();
        let notify_path = handle.file_path().to_string();
        let load_handle = handle.clone();
        let load = move || {
            let (font, err) = match loader(load_handle.file_path()) {
                Ok(f) => (Some(f), String::new()),
                Err(e) => (None, e),
            };
            load_handle.finish(font, err);
        };
        // The listener runs after the finish, on whichever thread loaded (the C++ notifies from
        // its load lambda, outside `finish`, reading the listener current at that moment).
        let listener_slot = self.listener.clone();
        let load_and_notify = move || {
            load();
            let listener = listener_slot.lock().unwrap().clone();
            if let Some(f) = &listener {
                f(&notify_path);
            }
        };
        if now || path.is_empty() {
            load_and_notify();
        } else {
            std::thread::spawn(load_and_notify);
        }
        handle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_engine::audio_edit::{encode_wav, Document, WavFormat};

    fn audio(channels: Vec<Vec<f32>>, rate: f64, loop_start: i64, loop_end: i64) -> Audio {
        Audio { channels, sample_rate: rate, loop_start, loop_end }
    }

    /// A synthetic decoder: `a440.wav` mono, `stereo.wav` stereo, `short.wav` mono with a `smpl`
    /// loop; everything else fails, like a missing file.
    fn decoder(path: &str, out: &mut Audio) -> bool {
        match path {
            p if p.ends_with("a440.wav") => {
                *out = audio(vec![vec![0.5f32; 44100]], 44100.0, -1, -1);
                true
            }
            p if p.ends_with("stereo.wav") => {
                *out = audio(vec![vec![0.25f32; 22050], vec![-0.25f32; 22050]], 44100.0, -1, -1);
                true
            }
            p if p.ends_with("short.wav") => {
                *out = audio(vec![vec![0.5f32; 8820]], 44100.0, 2205, 4410);
                true
            }
            p if p.ends_with("tone.wav") || p.ends_with("low.wav") || p.ends_with("high.wav") => {
                *out = audio(vec![vec![0.5f32; 4410]], 44100.0, -1, -1);
                true
            }
            _ => false,
        }
    }

    fn load(text: &str, folder: &str, name: &str) -> (Result<Font, String>, LoadReport) {
        let hooks = Hooks::new(&decoder);
        let mut report = LoadReport::default();
        let r = load_text(text, folder, name, &hooks, &mut report);
        (r, report)
    }

    #[test]
    fn loads_like_issue22_sfz_loads_and_plays() {
        // The model half of `issue22_sfz_loads_and_plays_at_the_regions_pitch`: the same SFZ,
        // the same report and font shape (playback is the SoundFont voice engine's).
        let text = concat!(
            "<control> default_path=Samples/\n",
            "<region> sample=a440.wav lokey=60 hikey=80 pitch_keycenter=a4\n",
            "<region> sample=stereo.wav lokey=81 hikey=90 pitch_keycenter=57 loop_mode=one_shot\n",
            "<region> sample=missing.wav key=100\n",
        );
        let (font, report) = load(text, "/dir", "Test Piano");
        let font = font.expect("loads");
        assert_eq!(font.name, "Test Piano");
        assert_eq!(font.presets.len(), 1);
        assert_eq!(font.presets[0].name, "Test Piano");
        assert_eq!((report.regions, report.samples_loaded, report.samples_missing), (3, 2, 1));
        assert_eq!(report.missing, vec!["/dir/Samples/missing.wav".to_string()]);
        let regions = &font.presets[0].regions;
        assert_eq!(regions.len(), 3);

        let mono = regions[0];
        assert!(mono.sfz);
        assert_eq!((mono.lo_key, mono.hi_key, mono.root_key), (60, 80, 69)); // a4 = 69
        assert_eq!((mono.start, mono.end), (0, 44100));
        assert_eq!(mono.pan, 0.0);
        assert_eq!(font.samples[0], 16384); // lround(0.5 · 32767) = 16384, halfway away from zero
        assert_eq!(font.samples[44100], 0); // 8 frames of silence after the channel block
        assert_eq!(font.samples[44107], 0);

        // the stereo file: two regions, panned like an SF2 pair, 3 dB down
        let (l, r) = (regions[1], regions[2]);
        assert_eq!((l.lo_key, l.hi_key, l.root_key), (81, 90, 57));
        assert!(l.one_shot && r.one_shot);
        assert_eq!(l.pan, -0.5);
        assert_eq!(r.pan, 0.5);
        assert!((l.attenuation - 3.0103 / 0.04).abs() < 1e-3);
        assert_eq!(l.start, 44108); // mono block (44100 + 8) comes first in the pool
        assert_eq!(r.start, 44108 + 22050 + 8);
        assert_eq!(font.samples[l.start as usize], 8192); // lround(0.25 · 32767)
        assert_eq!(font.samples[r.start as usize], -8192);
        assert_eq!(font.samples.len(), 44108 + 2 * (22050 + 8));
    }

    #[test]
    fn loops_come_from_the_sample_or_the_opcodes() {
        let text = concat!(
            "<region> sample=short.wav key=62 pitch_keycenter=69\n",
            "<region> sample=short.wav key=63 pitch_keycenter=69 loop_mode=no_loop\n",
            "<region> sample=tone.wav key=64 loop_mode=loop_sustain loop_start=10 loop_end=99\n",
            "<region> sample=tone.wav key=65 loop_mode=loop_continuous\n",
        );
        let (font, report) = load(text, "/d", "L");
        let font = font.expect("loads");
        assert_eq!(report.samples_loaded, 2); // short.wav and tone.wav are cached
        let rs = &font.presets[0].regions;
        // the smpl loop, no loop_mode given: continuous over [2205, 4410)
        assert_eq!(rs[0].loop_mode, LoopMode::Continuous);
        assert_eq!((rs[0].loop_start, rs[0].loop_end), (2205, 4410));
        assert_eq!(rs[0].start, 0);
        assert_eq!(rs[1].start, 0); // the same cached block
        assert_eq!(rs[1].loop_mode, LoopMode::None);
        assert!(rs[1].one_shot == false);
        // explicit sustain loop: loop_end is inclusive in SFZ, so +1
        assert_eq!(rs[2].loop_mode, LoopMode::UntilRelease);
        assert_eq!(rs[2].start, 8828); // tone.wav's block follows short.wav's (8820 + 8)
        assert_eq!((rs[2].loop_start, rs[2].loop_end), (8838, 8928));
        // a continuous loop with no points falls back to the whole played span
        assert_eq!(rs[3].loop_mode, LoopMode::Continuous);
        assert_eq!((rs[3].loop_start, rs[3].loop_end), (rs[3].start, rs[3].end));
    }

    #[test]
    fn envelopes_filter_and_lfos_map_like_the_cpp() {
        let text = concat!(
            "<region> sample=tone.wav key=60 ampeg_delay=0.01 ampeg_attack=0.02 ampeg_hold=0.03 ampeg_decay=0.04 ",
            "ampeg_sustain=50 ampeg_release=0 amp_veltrack=25 delay=0.005 volume=-6 gain=2 amplitude=50 ",
            "cutoff=2000 resonance=4 fil_type=lpf_2p fileg_delay=0.1 fileg_sustain=25 fileg_depth=1200 ",
            "amplfo_freq=5 amplfo_delay=0.2 amplfo_depth=3 fillfo_depth=-400 pitchlfo_freq=4 pitchlfo_depth=50 ",
            "group=1 off_by=2 off_mode=normal seq_length=4 seq_position=9 lorand=0.1 hirand=0.9 trigger=release sw_last=24\n",
            "<region> sample=tone.wav key=61 pitcheg_attack=0.3 pitcheg_depth=200 cutoff=100 fil_type=hpf\n",
            "<region> sample=tone.wav key=62 fillfo_freq=10 fillfo_delay=0.7\n",
        );
        let (font, _) = load(text, "/d", "E");
        let font = font.expect("loads");
        let rs = &font.presets[0].regions;

        let r = rs[0];
        assert_eq!(r.amp_env.delay, 0.01 + 0.005); // ampeg_delay + delay
        assert_eq!(r.amp_env.attack, 0.02);
        assert_eq!(r.amp_env.hold, 0.03);
        assert_eq!(r.amp_env.decay, 0.04);
        assert_eq!(r.amp_env.sustain, 0.5);
        assert_eq!(r.amp_env.release, 0.001); // max(0.001, ampeg_release=0)
        assert_eq!(r.amp_vel_track, 0.25);
        // −6 + 2 dB, then amplitude 50 → −6.02 dB more; attenuation = −db / 0.04
        let db = -4.0f32 + 20.0f32 * (0.5f32).log10();
        assert!((r.attenuation - (-db / 0.04)).abs() < 1e-3, "{}", r.attenuation);
        assert_eq!(r.filter_fc, abs_cents(2000.0).clamp(1500, 13500));
        assert_eq!(r.filter_q, 40);
        assert_eq!(r.mod_env.delay, 0.1);
        assert_eq!(r.mod_env.sustain, 0.25);
        assert_eq!(r.mod_env_to_filter_fc, 1200);
        assert_eq!(r.mod_env_to_pitch, 0);
        assert_eq!(r.freq_mod_lfo, abs_cents(5.0));
        assert_eq!(r.delay_mod_lfo, 0.2);
        assert_eq!(r.mod_lfo_to_volume, -30); // lround(−10 · 3)
        assert_eq!(r.mod_lfo_to_filter_fc, -400);
        assert_eq!(r.freq_vib_lfo, abs_cents(4.0));
        assert_eq!(r.vib_lfo_to_pitch, 50);
        assert_eq!((r.group, r.off_by), (1, 2));
        assert!(!r.off_fast);
        assert_eq!((r.seq_length, r.seq_position), (4, 4)); // position clamped to the length
        assert_eq!((r.lo_rand, r.hi_rand), (0.1, 0.9));
        assert!(r.release_trigger);
        assert_eq!(r.switch_last, 24);

        // pitcheg is the fallback modulation envelope; a non-lpf fil_type leaves the filter alone
        let r = rs[1];
        assert_eq!(r.mod_env.attack, 0.3);
        assert_eq!(r.mod_env_to_pitch, 200);
        assert_eq!(r.mod_env_to_filter_fc, 0);
        assert_eq!((r.filter_fc, r.filter_q), (13500, 0));
        assert_eq!(r.amp_env.release, 0.001); // default, not the opcode's 0
        assert!(r.off_fast);
        assert!(!r.release_trigger);
        assert_eq!(r.switch_last, -1);

        // fillfo alone also drives the modulation LFO (its own delay/freq), with no volume depth
        let r = rs[2];
        assert_eq!(r.freq_mod_lfo, abs_cents(10.0));
        assert_eq!(r.delay_mod_lfo, 0.7);
        assert_eq!(r.mod_lfo_to_volume, 0);
    }

    #[test]
    fn key_switches_round_robin_and_random_opcodes_carry_to_regions() {
        // The regions of `issue22_sfz_round_robin_random_and_key_switches`, as a model.
        let text = concat!(
            "<group> key=60 pitch_keycenter=60 seq_length=2\n",
            "<region> sample=low.wav seq_position=1\n",
            "<region> sample=high.wav seq_position=2\n",
            "<global> sw_lokey=24 sw_hikey=25 sw_default=24\n",
            "<region> sample=low.wav key=62 pitch_keycenter=62 sw_last=24\n",
            "<region> sample=high.wav key=62 pitch_keycenter=62 sw_last=25\n",
            "<region> sample=low.wav key=64 pitch_keycenter=64 lorand=0 hirand=0.5\n",
            "<region> sample=high.wav key=64 pitch_keycenter=64 lorand=0.5 hirand=1\n",
        );
        let (font, report) = load(text, "/d", "RR");
        let font = font.expect("loads");
        assert_eq!((font.switch_lo, font.switch_hi, font.switch_default), (24, 25, 24));
        assert_eq!(report.samples_loaded, 2); // low.wav / high.wav cached across regions
        let rs = &font.presets[0].regions;
        assert_eq!(rs.len(), 6);
        assert_eq!((rs[0].seq_length, rs[0].seq_position), (2, 1));
        assert_eq!(rs[0].start, rs[2].start); // low.wav block reused
        assert_ne!(rs[0].start, rs[1].start);
        assert_eq!(rs[2].switch_last, 24);
        assert_eq!(rs[3].switch_last, 25);
        assert_eq!((rs[4].lo_rand, rs[4].hi_rand), (0.0, 0.5));
        assert_eq!((rs[5].lo_rand, rs[5].hi_rand), (0.5, 1.0));
        assert_eq!((rs[4].lo_key, rs[4].root_key), (64, 64));
    }

    #[test]
    fn skips_generated_and_out_of_range_regions_and_counts_unknowns_once() {
        let text = concat!(
            "<region> sample=*sine lokey=99 hikey=1\n", // generated wave: skipped before any range check
            "<region> sample=tone.wav lokey=90 hikey=80\n", // lo > hi: skipped after loading
            "<region> sample=tone.wav lovel=100 hivel=50\n", // loVel > hiVel: skipped
            "<region> sample=tone.wav key=60 bogus_op=1 other_unknown=2 bogus_op=3 __weird=4\n",
        );
        let (font, report) = load(text, "/d", "S");
        let font = font.expect("loads");
        assert_eq!(font.presets[0].regions.len(), 1);
        assert_eq!(report.regions, 1);
        assert_eq!(report.samples_loaded, 1); // the three tone.wav regions share one load
        assert_eq!(report.unknown_opcodes, 2); // bogus_op counted once, __weird ignored
        let r = font.presets[0].regions[0];
        assert_eq!((r.lo_key, r.hi_key, r.lo_vel, r.hi_vel), (60, 60, 1, 127));
    }

    #[test]
    fn offset_end_and_note_offsets_are_applied() {
        let text = concat!(
            "<control> note_offset=2 octave_offset=-1 default_path=\n",
            "<region> sample=tone.wav lokey=c4 hikey=c4 offset=10 end=99 tune=5 pitch=7 transpose=1.9 pitch_keytrack=50.5\n",
            "<region> sample=tone.wav lokey=200 hikey=200 lovel=-3 hivel=300\n",
        );
        let (font, _) = load(text, "/d", "O");
        let font = font.expect("loads");
        let rs = &font.presets[0].regions;
        let r = rs[0];
        assert_eq!(r.lo_key, 50); // c4 (60) + note_offset 2 + octave_offset −1 · 12
        assert_eq!(r.hi_key, 50);
        assert_eq!(r.root_key, 60); // the default center 60 is a fallback: no note offset added
        assert_eq!((r.start, r.end), (10, 100)); // end is inclusive in SFZ
        assert_eq!(r.tune, 5); // tune wins over pitch
        assert_eq!(r.transpose, 1); // (int) truncation
        assert_eq!(r.key_track, 50);
        let r = rs[1];
        assert_eq!((r.lo_key, r.hi_key), (127, 127)); // clamped after the offset
        assert_eq!((r.lo_vel, r.hi_vel), (0, 127));
    }

    #[test]
    fn errors_match_the_cpp_strings() {
        // nothing playable, nothing missing
        let (r, report) = load("<region> lokey=1", "/d", "empty");
        assert_eq!(r.unwrap_err(), "no playable region");
        assert_eq!(report.samples_missing, 0);
        // every sample missing
        let (r, report) = load("<region> sample=nope.wav key=60", "/d", "miss");
        assert_eq!(r.unwrap_err(), "its samples were not found");
        assert_eq!((report.samples_missing, report.missing.len()), (1, 1));
        // a generated wave alone: skipped, and not "missing"
        let (r, report) = load("<region> sample=*sine key=60", "/d", "gen");
        assert_eq!(r.unwrap_err(), "no playable region");
        assert_eq!(report.samples_missing, 0);
    }

    #[test]
    fn the_installed_decoder_is_tried_after_the_wav_one() {
        let wav = |path: &str, out: &mut Audio| -> bool {
            if !path.ends_with(".wav") {
                return false; // the WAV reader serves only WAV paths here
            }
            *out = audio(vec![vec![0.5f32; 10]], 22050.0, -1, -1);
            true
        };
        let other = |path: &str, out: &mut Audio| -> bool {
            if path.ends_with("x.flac") {
                *out = audio(vec![vec![0.25f32; 10]], 48000.0, -1, -1);
                true
            } else {
                false
            }
        };
        let hooks = Hooks { decode: &other, ..Hooks::new(&wav) };
        let mut report = LoadReport::default();
        let font = load_text(
            "<region> sample=x.wav key=60\n<region> sample=x.flac key=61\n<region> sample=x.ogg key=62\n",
            "/d",
            "D",
            &hooks,
            &mut report,
        )
        .expect("loads");
        let rs = &font.presets[0].regions;
        assert_eq!(rs[0].sample_rate, 22050); // the WAV decoder won for x.wav
        assert_eq!(rs[1].sample_rate, 48000); // the installed decoder for the FLAC
        assert_eq!(report.samples_missing, 1); // x.ogg served by neither
    }

    #[test]
    fn includes_resolve_through_the_folder_and_case_fallback() {
        let text = "<region> sample=tone.wav key=60\n#include \"sub\\part.sfz\"\n";
        let read_include = |p: &str| -> Option<String> {
            match p {
                "/d/Sub/PART.sfz" => Some("<region> sample=low.wav key=72".to_string()),
                _ => None,
            }
        };
        let resolve = |p: &str| -> String {
            if p == "/d/sub/part.sfz" { "/d/Sub/PART.sfz".to_string() } else { p.to_string() }
        };
        // path_exists is false, so sample paths resolve through the same callback (identity here)
        let hooks = Hooks { read_include: &read_include, resolve_existing: &resolve, ..Hooks::new(&decoder) };
        let mut report = LoadReport::default();
        let font = load_text(text, "/d", "I", &hooks, &mut report).expect("loads");
        let rs = &font.presets[0].regions;
        assert_eq!(rs.len(), 2);
        assert_eq!(rs[1].lo_key, 72);
    }

    #[test]
    fn load_file_reads_text_and_stamps_path_and_stem() {
        let hooks = Hooks::new(&decoder);
        let mut report = LoadReport::default();
        let read_text = |p: &str| -> Option<String> {
            (p == "/kit/Test Piano.sfz").then(|| "<region> sample=tone.wav key=60".to_string())
        };
        let font = load_file("/kit/Test Piano.sfz", &read_text, &hooks, &mut report).expect("loads");
        assert_eq!(font.path, "/kit/Test Piano.sfz");
        assert_eq!(font.name, "Test Piano");
        assert_eq!(font.presets[0].name, "Test Piano");

        let mut report = LoadReport::default();
        let err = load_file("/kit/nope.sfz", &read_text, &hooks, &mut report).unwrap_err();
        assert_eq!(err, "file not found");
    }

    #[test]
    fn decode_wav_bytes_keeps_the_smpl_loop() {
        let mut doc = Document::new();
        doc.audio.sample_rate = 44100.0;
        doc.audio.channels = vec![vec![0.5f32; 8820]];
        doc.loop_start = 2205;
        doc.loop_end = 4410;
        let bytes = encode_wav(&doc, WavFormat::Int16);
        let mut out = Audio::default();
        assert!(decode_wav_bytes(&bytes, &mut out));
        assert_eq!(out.sample_rate, 44100.0);
        assert_eq!(out.channels.len(), 1);
        assert_eq!(out.channels[0].len(), 8820);
        assert_eq!((out.loop_start, out.loop_end), (2205, 4410));
        // not a WAV / no frames: false, like `decodeWavFile`
        let mut out = Audio::default();
        assert!(!decode_wav_bytes(b"not a wav file at all", &mut out));
        let mut empty = Document::new();
        empty.audio.sample_rate = 44100.0;
        empty.audio.channels = vec![Vec::new()];
        assert!(!decode_wav_bytes(&encode_wav(&empty, WavFormat::Int16), &mut out));
    }

    #[test]
    fn find_preset_follows_soundfont_cpp() {
        let p = |bank, program| Preset { bank, program, ..Preset::default() };
        let font = Font { presets: vec![p(0, 10), p(0, 20), p(128, 0)], ..Font::default() };
        assert_eq!(font.find_preset(0, 20), 1); // exact
        assert_eq!(font.find_preset(128, 5), 2); // a kit asked for: any kit
        assert_eq!(font.find_preset(9, 20), 1); // same program in bank 0
        assert_eq!(font.find_preset(9, 99), 0); // otherwise the first
        assert_eq!(Font::default().find_preset(0, 0), -1);
    }

    #[test]
    fn numeric_helpers_parse_leading_values_like_stof_and_stol() {
        assert_eq!(to_float("12.5x", 0.0), 12.5);
        assert_eq!(to_float("-3", 0.0), -3.0);
        assert_eq!(to_float(".5", 0.0), 0.5);
        assert_eq!(to_float("1e2", 0.0), 100.0);
        assert_eq!(to_float("1e", 0.0), 1.0); // the exponent needs digits, like strtof
        assert_eq!(to_float("x", 7.0), 7.0);
        assert_eq!(to_float("", 7.0), 7.0);
        assert_eq!(to_int("42abc", 0), 42);
        assert_eq!(to_int("-7", 0), -7);
        assert_eq!(to_int("+7", 0), 7);
        assert_eq!(to_int("x", 9), 9);
        assert_eq!(abs_cents(440.0), (1200.0f64 * (440.0 / 8.176f64).log2()).round() as i32);
        assert_eq!(abs_cents(0.0), abs_cents(1.0)); // max(1, hz)
    }

    fn test_library() -> (FontLibrary, std::sync::Arc<std::sync::atomic::AtomicUsize>, std::sync::Arc<std::sync::Mutex<String>>) {
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let stamp = std::sync::Arc::new(std::sync::Mutex::new("1:1".to_string()));
        let loader_calls = calls.clone();
        let loader: std::sync::Arc<dyn Fn(&str) -> Result<Font, String> + Send + Sync> =
            std::sync::Arc::new(move |path: &str| {
                loader_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if path == "bad.sf2" {
                    Err("not a SoundFont (no RIFF sfbk header)".to_string())
                } else {
                    Ok(Font { name: format!("font:{path}"), ..Font::default() })
                }
            });
        let stamp_inner = stamp.clone();
        let stamp_fn: std::sync::Arc<dyn Fn(&str) -> String + Send + Sync> =
            std::sync::Arc::new(move |_path: &str| stamp_inner.lock().unwrap().clone());
        (FontLibrary::new(loader, stamp_fn), calls, stamp)
    }

    #[test]
    fn font_library_get_now_loads_and_notifies() {
        let (lib, calls, _stamp) = test_library();
        let heard = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let heard2 = heard.clone();
        lib.set_listener(Some(std::sync::Arc::new(move |p: &str| heard2.lock().unwrap().push(p.to_string()))));
        let h = lib.get_now("a.sf2");
        assert!(h.finished());
        assert_eq!(h.file_path(), "a.sf2");
        assert_eq!(h.error(), "");
        assert_eq!(h.font().expect("loaded").name, "font:a.sf2");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(*heard.lock().unwrap(), vec!["a.sf2".to_string()]);
        // a second get_now on the unchanged file is a cache hit: no load, no notification
        let h2 = lib.get_now("a.sf2");
        assert!(std::sync::Arc::ptr_eq(&h.inner, &h2.inner));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(heard.lock().unwrap().len(), 1);
    }

    #[test]
    fn font_library_reloads_when_the_stamp_changes_and_expires() {
        let (lib, calls, stamp) = test_library();
        let h = lib.get_now("a.sf2");
        assert!(h.font().is_some());
        // the file changed: a new handle, a second load
        *stamp.lock().unwrap() = "2:1".to_string();
        let h2 = lib.get_now("a.sf2");
        assert!(!std::sync::Arc::ptr_eq(&h.inner, &h2.inner));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
        // dropping every handle expires the cache entry: the next get loads again
        drop(h);
        drop(h2);
        let h3 = lib.get_now("a.sf2");
        assert!(h3.font().is_some());
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[test]
    fn font_library_background_load_wait_and_error() {
        let (lib, _calls, _stamp) = test_library();
        let h = lib.get("bad.sf2");
        assert!(h.wait(5000));
        assert!(h.finished());
        assert!(h.font().is_none());
        assert_eq!(h.error(), "not a SoundFont (no RIFF sfbk header)");
        // an empty path loads on the calling thread even through get()
        let h = lib.get("");
        assert!(h.finished());
        assert_eq!(h.font().expect("loaded").name, "font:");
    }

    #[test]
    fn font_handle_wait_times_out_while_loading() {
        let loader: std::sync::Arc<dyn Fn(&str) -> Result<Font, String> + Send + Sync> = std::sync::Arc::new(|path: &str| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            Ok(Font { name: path.to_string(), ..Font::default() })
        });
        let stamp: std::sync::Arc<dyn Fn(&str) -> String + Send + Sync> = std::sync::Arc::new(|_| "s".to_string());
        let lib = FontLibrary::new(loader, stamp);
        let h = lib.get("slow.sf2");
        assert!(!h.wait(1));
        assert!(h.wait(5000));
        assert_eq!(h.font().expect("loaded").name, "slow.sf2");
        // get_now on the cached, finished handle returns at once
        let h2 = lib.get_now("slow.sf2");
        assert!(h2.finished());
    }

    #[test]
    fn font_library_listener_can_be_replaced_and_cleared() {
        let (lib, _calls, stamp) = test_library();
        let heard = std::sync::Arc::new(std::sync::Mutex::new(0usize));
        let heard2 = heard.clone();
        lib.set_listener(Some(std::sync::Arc::new(move |_p: &str| *heard2.lock().unwrap() += 1)));
        let _ = lib.get_now("a.sf2");
        assert_eq!(*heard.lock().unwrap(), 1);
        lib.set_listener(None);
        *stamp.lock().unwrap() = "9:9".to_string();
        let _ = lib.get_now("a.sf2");
        assert_eq!(*heard.lock().unwrap(), 1); // cleared: no notification
    }

    #[test]
    fn sfz_font_loader_loads_an_sfz_file() {
        let read_text: std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync> = std::sync::Arc::new(|p: &str| {
            (p == "/kit/piano.sfz").then(|| "<region> sample=tone.wav key=60".to_string())
        });
        let read_bytes: std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync> =
            std::sync::Arc::new(|_p: &str| None);
        let decode: std::sync::Arc<dyn Fn(&str, &mut Audio) -> bool + Send + Sync> = std::sync::Arc::new(decoder);
        let loader = sfz_font_loader(read_text, read_bytes, decode);
        let stamp: std::sync::Arc<dyn Fn(&str) -> String + Send + Sync> = std::sync::Arc::new(file_stamp);
        let lib = FontLibrary::new(loader, stamp);
        let h = lib.get_now("/kit/piano.sfz");
        let font = h.font().expect("loads");
        assert_eq!(font.name, "piano");
        assert_eq!(font.presets[0].regions.len(), 1);
        let err = lib.get_now("/kit/missing.sfz");
        assert!(err.wait(5000));
        assert_eq!(err.error(), "file not found");
    }

    #[test]
    fn file_stamp_marks_missing_and_existing_files() {
        assert_eq!(file_stamp("/definitely/not/a/font.sf2"), "missing");
        let path = std::env::temp_dir().join(format!("lynx-core-g-stamp-{}", std::process::id()));
        std::fs::write(&path, b"12345").expect("write");
        let stamp = file_stamp(path.to_str().expect("utf8 path"));
        assert!(stamp.starts_with("5:"), "{stamp}");
        std::fs::write(&path, b"1234567").expect("rewrite");
        let stamp2 = file_stamp(path.to_str().expect("utf8 path"));
        assert!(stamp2.starts_with("7:"), "{stamp2}");
        let _ = std::fs::remove_file(&path);
        assert_eq!(file_stamp(path.to_str().expect("utf8 path")), "missing");
    }
}
