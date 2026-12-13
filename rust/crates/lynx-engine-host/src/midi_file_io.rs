//! Port of `src/engine/MidiFileIo.{h,cpp}`: MIDI files (.mid) as a project, notes into a channel, and
//! pattern / song export.
//!
//! The Standard MIDI File reader and writer are here (JUCE's `MidiFile` in the C++); the import model
//! (`ParsedMidi`, `Options`, `importInto`) and the key regions come from `lynx-midi`, the Song model from
//! `lynx-core`. Writing a file goes through a temporary file, a checked write, a flush and a rename
//! (`engine/SafeWrite.h`), so a failed write never replaces the good file.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use lynx_core::song::automation::{PatternEvent, tempo_from_value, value_from_tempo};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{ClipKind, stretched_clips_loop};
use lynx_core::song::meter::{PPQ, TICKS_PER_STEP, meter_unit};
use lynx_core::song::note::Note;
use lynx_core::song::notechance;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::patternblocks;
use lynx_core::song::project::PlayMode;
use lynx_core::song::scheduler::pattern_clip_stops_at;
use lynx_core::song::song::Song;
use lynx_core::song::tempomap;
use lynx_midi::keyregions::{self, Key, State, StateKind};
use lynx_midi::midi_import::{self, KeyChange, Options, ParsedMidi, RawEvent};

// --- Standard MIDI File reading ----------------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum Meta {
    Tempo(f64), // seconds per quarter note
    TimeSignature(i32, i32),
    TrackName(String),
    KeySignature(i32, bool),
    Text(u8, String),
    Other,
}

#[derive(Clone, Debug)]
enum Msg {
    NoteOn { channel: u8, key: u8, velocity: u8 },
    NoteOff { channel: u8, key: u8 },
    Controller { channel: u8, controller: u8, value: u8 },
    Program { channel: u8, program: u8 },
    PitchWheel { channel: u8, value: u16 },
    Meta(Meta),
}

#[derive(Clone, Debug)]
struct Event {
    tick: i64,
    msg: Msg,
}

#[derive(Clone, Debug)]
struct Smf {
    /// ticks per quarter note, or 0 for SMPTE (then the events' ticks are converted through seconds)
    ppq: f64,
    /// SMPTE frames per second and ticks per frame (0 for a PPQ file)
    smpte_fps: f64,
    ticks_per_frame: f64,
    tracks: Vec<Vec<Event>>,
}

fn be16(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]))
}

fn be32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*d.get(at)?, *d.get(at + 1)?, *d.get(at + 2)?, *d.get(at + 3)?]))
}

fn read_vlq(d: &[u8], at: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    for _ in 0..4 {
        let b = *d.get(*at)?;
        *at += 1;
        value = (value << 7) | (b & 0x7f) as u32;
        if b & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn channel_data_len(status: u8) -> usize {
    match status & 0xf0 {
        0xc0 | 0xd0 => 1,
        _ => 2,
    }
}

fn parse_track(d: &[u8], start: usize, end: usize) -> Option<Vec<Event>> {
    let mut at = start;
    let mut tick = 0i64;
    let mut running = 0u8;
    let mut events = Vec::new();
    while at < end {
        tick += read_vlq(d, &mut at)? as i64;
        let mut status = *d.get(at)?;
        if status < 0x80 {
            status = running;
        } else {
            at += 1;
            running = status;
        }
        if status == 0xff {
            let kind = *d.get(at)?;
            at += 1;
            let len = read_vlq(d, &mut at)? as usize;
            let body = d.get(at..at + len)?;
            at += len;
            let msg = match kind {
                0x51 if len >= 3 => Meta::Tempo(((body[0] as u32) << 16 | (body[1] as u32) << 8 | body[2] as u32) as f64 / 1.0e6),
                0x58 if len >= 2 => Meta::TimeSignature(body[0] as i32, 1i32 << body[1].min(7)),
                0x03 => Meta::TrackName(String::from_utf8_lossy(body).into_owned()),
                0x59 if len >= 2 => Meta::KeySignature(body[0] as i8 as i32, body[1] != 0),
                0x06 => Meta::Text(6, String::from_utf8_lossy(body).into_owned()),
                _ => Meta::Other,
            };
            events.push(Event { tick, msg: Msg::Meta(msg) });
        } else if status == 0xf0 || status == 0xf7 {
            let len = read_vlq(d, &mut at)? as usize;
            at += len;
        } else {
            let channel = status & 0x0f;
            let data1 = *d.get(at)?;
            at += 1;
            let data2 = if channel_data_len(status) > 1 { *d.get(at)? } else { 0 };
            if channel_data_len(status) > 1 {
                at += 1;
            }
            let msg = match status & 0xf0 {
                0x80 => Msg::NoteOff { channel, key: data1 },
                0x90 => Msg::NoteOn { channel, key: data1, velocity: data2 },
                0xb0 => Msg::Controller { channel, controller: data1, value: data2 },
                0xc0 => Msg::Program { channel, program: data1 },
                0xe0 => Msg::PitchWheel { channel, value: ((data2 as u16) << 7) | data1 as u16 },
                0xa0 | 0xd0 => Msg::Controller { channel, controller: data1, value: data2 },
                _ => Msg::Controller { channel, controller: data1, value: data2 },
            };
            events.push(Event { tick, msg });
        }
    }
    Some(events)
}

/// Reads an SMF, skipping chunk types other than `MThd` / `MTrk` (the C++ strips them first: JUCE's
/// reader counts every chunk against the header's track count).
fn parse_smf(data: &[u8]) -> Option<Smf> {
    if data.get(0..4)? != b"MThd" {
        return None;
    }
    let header_len = be32(data, 4)? as usize;
    let division = be16(data, 12)?;
    let mut smf = Smf {
        ppq: if division & 0x8000 != 0 { 0.0 } else { division as f64 },
        smpte_fps: 0.0,
        ticks_per_frame: 0.0,
        tracks: Vec::new(),
    };
    if division & 0x8000 != 0 {
        // SMPTE: a negative frames-per-second byte and ticks per frame
        smf.smpte_fps = 256.0 - (division >> 8) as f64;
        smf.ticks_per_frame = (division & 0xff) as f64;
    }
    let mut at = 8 + header_len;
    while at + 8 <= data.len() {
        let id = data.get(at..at + 4)?;
        let size = be32(data, at + 4)? as usize;
        let end = (at + 8 + size).min(data.len());
        if id == b"MTrk" {
            smf.tracks.push(parse_track(data, at + 8, end)?);
        }
        at += 8 + size;
    }
    Some(smf)
}

impl Smf {
    fn to_ticks(&self, raw: i64, bpm: f64) -> i64 {
        if self.ppq > 0.0 {
            (raw as f64 * PPQ as f64 / self.ppq).round() as i64
        } else {
            let seconds = if self.smpte_fps > 0.0 && self.ticks_per_frame > 0.0 {
                raw as f64 / (self.smpte_fps * self.ticks_per_frame)
            } else {
                raw as f64
            };
            (seconds * bpm / 60.0 * PPQ as f64).round() as i64
        }
    }
}

struct Parsed {
    tracks: Vec<Vec<Note>>,
    names: Vec<String>,
    midi_channels: Vec<Vec<i32>>,
    bpm: f64,
    numerator: i32,
    denominator: i32,
    tempos: Vec<PatternEvent>,
    keys: Vec<KeyChange>,
}

fn collect_tempos(smf: &Smf, out: &mut Vec<PatternEvent>, bpm: f64) {
    for track in &smf.tracks {
        for e in track {
            if let Msg::Meta(Meta::Tempo(seconds)) = &e.msg {
                if *seconds > 0.0 {
                    out.push(PatternEvent {
                        tick: smf.to_ticks(e.tick, bpm),
                        value: value_from_tempo(midi_import::midi_tempo_bpm(*seconds)),
                    });
                }
            }
        }
    }
    out.sort_by_key(|e| e.tick);
}

fn collect_keys(smf: &Smf, out: &mut Vec<KeyChange>, bpm: f64) {
    let mut signatures: Vec<(i64, Key)> = Vec::new();
    let mut texts: Vec<(i64, Key)> = Vec::new();
    for track in &smf.tracks {
        for e in track {
            match &e.msg {
                Msg::Meta(Meta::KeySignature(sharps, minor)) => signatures.push((
                    smf.to_ticks(e.tick, bpm),
                    keyregions::key_from_midi_signature(*sharps, *minor),
                )),
                Msg::Meta(Meta::Text(6, text)) => {
                    if let Some(key) = keyregions::key_from_midi_text(text) {
                        texts.push((smf.to_ticks(e.tick, bpm), key));
                    }
                }
                _ => {}
            }
        }
    }
    for (tick, key) in texts {
        // the exact scale wins over the signature at its tick
        signatures.retain(|s| s.0 != tick);
        signatures.push((tick, key));
    }
    signatures.sort_by_key(|s| s.0);
    out.extend(signatures.into_iter().map(|(tick, key)| KeyChange { tick, root: key.root, fl_scale: key.fl_scale }));
}

fn parse(data: &[u8]) -> Result<Parsed, String> {
    let smf = parse_smf(data).ok_or_else(|| "not a valid MIDI file".to_string())?;
    let mut out = Parsed {
        tracks: Vec::new(),
        names: Vec::new(),
        midi_channels: Vec::new(),
        bpm: 120.0,
        numerator: 0,
        denominator: 4,
        tempos: Vec::new(),
        keys: Vec::new(),
    };
    const NOTE_COLOUR_COUNT: i32 = 16;

    for track in &smf.tracks {
        // pair note offs with the note ons before them (JUCE's updateMatchedPairs)
        let mut pending: Vec<(usize, u8, u8)> = Vec::new(); // (note index, channel, key)
        let mut notes: Vec<Note> = Vec::new();
        let mut channels: Vec<i32> = Vec::new();
        let mut name = String::new();
        for e in track {
            match &e.msg {
                Msg::Meta(Meta::Tempo(_)) => {}
                Msg::Meta(Meta::TimeSignature(num, den)) => {
                    if out.numerator == 0 && *num > 0 && *den > 0 {
                        out.numerator = *num;
                        out.denominator = *den;
                    }
                }
                Msg::Meta(Meta::TrackName(n)) => {
                    if name.is_empty() {
                        name = n.clone();
                    }
                }
                Msg::NoteOn { channel, key, velocity } if *velocity > 0 => {
                    let start = smf.to_ticks(e.tick, out.bpm);
                    let mut n = Note { start, length: TICKS_PER_STEP, key: *key as i32, velocity: *velocity as f32 / 127.0, ..Default::default() };
                    n.colour = ((*channel as i32) - 1).clamp(0, NOTE_COLOUR_COUNT - 1);
                    pending.push((notes.len(), *channel, *key));
                    notes.push(n);
                    channels.push(((*channel as i32) - 1).clamp(0, 15));
                }
                Msg::NoteOn { channel, key, .. } | Msg::NoteOff { channel, key } => {
                    if let Some(pos) = pending.iter().position(|p| p.1 == *channel && p.2 == *key) {
                        let (index, _, _) = pending.remove(pos);
                        let end = smf.to_ticks(e.tick, out.bpm);
                        notes[index].length = (end - notes[index].start).max(1);
                    }
                }
                _ => {}
            }
        }
        if !notes.is_empty() {
            out.tracks.push(notes);
            out.names.push(name);
            out.midi_channels.push(channels);
        }
    }

    collect_tempos(&smf, &mut out.tempos, out.bpm);
    collect_keys(&smf, &mut out.keys, out.bpm);
    if let Some(first) = out.tempos.first() {
        out.bpm = tempo_from_value(first.value).round();
    }
    if out.tracks.is_empty() {
        return Err("the file has no notes".to_string());
    }
    Ok(out)
}

/// The file's parsed events as `lynx-midi`'s import model (Piano roll's "Paste from MIDI clipboard").
fn parse_stream(data: &[u8]) -> Result<ParsedMidi, String> {
    let smf = parse_smf(data).ok_or_else(|| "not a valid MIDI file".to_string())?;
    let mut out = ParsedMidi::default();
    for (t, track) in smf.tracks.iter().enumerate() {
        let mut name = String::new();
        for e in track {
            match &e.msg {
                Msg::Meta(Meta::Tempo(_)) => {}
                Msg::Meta(Meta::TimeSignature(num, den)) => {
                    if out.numerator == 0 && *num > 0 && *den > 0 {
                        out.numerator = *num;
                        out.denominator = *den;
                    }
                }
                Msg::Meta(Meta::TrackName(n)) => {
                    if name.is_empty() {
                        name = n.clone();
                    }
                }
                Msg::NoteOn { channel, key, velocity } => out.events.push(RawEvent {
                    track: t as i32,
                    tick: smf.to_ticks(e.tick, out.bpm),
                    status: 0x90 | channel,
                    data1: *key,
                    data2: *velocity,
                }),
                Msg::NoteOff { channel, key } => out.events.push(RawEvent {
                    track: t as i32,
                    tick: smf.to_ticks(e.tick, out.bpm),
                    status: 0x80 | channel,
                    data1: *key,
                    data2: 0,
                }),
                Msg::Controller { channel, controller, value } => out.events.push(RawEvent {
                    track: t as i32,
                    tick: smf.to_ticks(e.tick, out.bpm),
                    status: 0xb0 | channel,
                    data1: *controller,
                    data2: *value,
                }),
                Msg::Program { channel, program } => out.events.push(RawEvent {
                    track: t as i32,
                    tick: smf.to_ticks(e.tick, out.bpm),
                    status: 0xc0 | channel,
                    data1: *program,
                    data2: 0,
                }),
                Msg::PitchWheel { channel, value } => out.events.push(RawEvent {
                    track: t as i32,
                    tick: smf.to_ticks(e.tick, out.bpm),
                    status: 0xe0 | channel,
                    data1: (value & 0x7f) as u8,
                    data2: (value >> 7) as u8,
                }),
                Msg::Meta(_) => {}
            }
        }
        out.track_names.push(name);
    }
    collect_tempos(&smf, &mut out.tempos, out.bpm);
    let mut keys = Vec::new();
    collect_keys(&smf, &mut keys, out.bpm);
    out.keys = keys;
    if let Some(first) = out.tempos.first() {
        out.bpm = tempo_from_value(first.value).round();
    }
    Ok(out)
}

/// The file's raw events, track names, first tempo and time signature.
pub fn parse_file(path: &Path) -> Result<ParsedMidi, String> {
    parse_stream(&fs::read(path).map_err(|e| e.to_string())?)
}

/// The same from a Standard MIDI File in memory.
pub fn parse_bytes(data: &[u8]) -> Result<ParsedMidi, String> {
    parse_stream(data)
}

// --- Standard MIDI File writing ----------------------------------------------------------------------------------

fn write_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut bytes = [0u8; 4];
    let mut n = 0;
    loop {
        bytes[n] = (value & 0x7f) as u8;
        value >>= 7;
        n += 1;
        if value == 0 {
            break;
        }
    }
    for i in (0..n).rev() {
        out.push(bytes[i] | if i > 0 { 0x80 } else { 0 });
    }
}

type Timed = (i64, Vec<u8>);

fn push_meta(events: &mut Vec<Timed>, tick: i64, kind: u8, body: &[u8]) {
    let mut bytes = vec![0xff, kind];
    write_vlq(&mut bytes, body.len() as u32);
    bytes.extend_from_slice(body);
    events.push((tick, bytes));
}

fn push_text(events: &mut Vec<Timed>, tick: i64, text: &str) {
    push_text_meta(events, tick, 0x03, text);
}

fn push_text_meta(events: &mut Vec<Timed>, tick: i64, kind: u8, text: &str) {
    push_meta(events, tick, kind, text.as_bytes());
}

fn push_tempo(events: &mut Vec<Timed>, tick: i64, bpm: f64) {
    let us = (60_000_000.0 / bpm.max(1.0)).round() as u32;
    push_meta(events, tick, 0x51, &[(us >> 16) as u8, (us >> 8) as u8, us as u8]);
}

fn push_time_signature(events: &mut Vec<Timed>, tick: i64, numerator: i32, denominator: i32) {
    let mut exponent = 0u8;
    let mut d = denominator.max(1);
    while d > 1 {
        d >>= 1;
        exponent += 1;
    }
    push_meta(events, tick, 0x58, &[numerator.max(1).min(255) as u8, exponent, 24, 8]);
}

fn push_key_signature(events: &mut Vec<Timed>, tick: i64, sharps: i32, minor: bool) {
    push_meta(events, tick, 0x59, &[sharps as i8 as u8, minor as u8]);
}

fn write_track(events: &mut Vec<Timed>) -> Vec<u8> {
    events.sort_by_key(|e| e.0); // stable: the insertion order at one tick
    let mut body = Vec::new();
    let mut last = 0;
    for (tick, bytes) in events.iter() {
        write_vlq(&mut body, (tick - last).max(0) as u32);
        body.extend_from_slice(bytes);
        last = *tick;
    }
    write_vlq(&mut body, 0);
    body.extend_from_slice(&[0xff, 0x2f, 0x00]);
    let mut out = Vec::new();
    out.extend_from_slice(b"MTrk");
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

fn write_smf(tracks: &mut [Vec<Timed>]) -> Vec<u8> {
    let chunks: Vec<Vec<u8>> = tracks.iter_mut().map(write_track).collect();
    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(chunks.len() as u16).to_be_bytes());
    out.extend_from_slice(&(PPQ as u16).to_be_bytes());
    for c in chunks {
        out.extend_from_slice(&c);
    }
    out
}

fn push_note(events: &mut Vec<Timed>, note: &Note) {
    let velocity = (note.velocity * 127.0).round().clamp(1.0, 127.0) as u8;
    let channel = (note.colour.clamp(0, 15) + 1) as u8;
    events.push((note.start, vec![0x90 | (channel - 1), note.key.clamp(0, 127) as u8, velocity]));
    events.push((note.start + note.length.max(1), vec![0x80 | (channel - 1), note.key.clamp(0, 127) as u8, 0]));
}

/// A Standard MIDI File of `notes` (muted ones left out): a tempo / time signature track and one track
/// named `track_name`.
pub fn write_notes(song: &Song, notes: &[Note], track_name: &str) -> Vec<u8> {
    let mut tempo = Vec::new();
    push_tempo(&mut tempo, 0, song.bpm);
    push_time_signature(&mut tempo, 0, song.beats_per_bar, meter_unit(song.beat_unit));
    let mut seq = Vec::new();
    push_text(&mut seq, 0, track_name);
    for n in notechance::realised(notes, song.chance_seed, 0, 0) {
        if !n.muted {
            push_note(&mut seq, &n);
        }
    }
    let mut tracks = [tempo, seq];
    write_smf(&mut tracks)
}

// --- Song import / export -----------------------------------------------------------------------------------------

/// New project: one channel (built-in synth) per MIDI track with notes, all in one pattern.
pub fn load_song(path: &Path) -> Result<Song, String> {
    let parsed = parse(&fs::read(path).map_err(|e| e.to_string())?)?;
    let mut song = Song::default();
    song.bpm = parsed.bpm;
    if parsed.numerator > 0 && meter_unit(parsed.denominator) == parsed.denominator {
        song.beats_per_bar = parsed.numerator.clamp(1, 16);
        song.beat_unit = parsed.denominator;
    }
    song.mixer = lynx_core::cowvector::CowVector::from_vec(Song::default_mixer(16));
    let mut pattern = Pattern { name: path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), ..Default::default() };
    for (t, notes) in parsed.tracks.iter().enumerate() {
        let mut c = ChannelDef {
            name: if parsed.names[t].is_empty() { format!("MIDI {}", t + 1) } else { parsed.names[t].clone() },
            instrument: InstrumentKind::Synth,
            volume: 0.6,
            ..Default::default()
        };
        c.mixer_track = song.claim_free_insert();
        song.channels.push(c);
        for mut n in notes.clone() {
            n.channel = t as i32;
            pattern.notes.push(n);
        }
    }
    midi_import::set_tempo_events(&mut pattern, &parsed.tempos, 0);
    for k in &parsed.keys {
        if keyregions::valid_fl_scale(k.fl_scale) {
            let key = Key { root: k.root, fl_scale: k.fl_scale };
            if k.tick <= 0 {
                keyregions::project_key_set(&mut song, Some(key));
            } else {
                keyregions::add_key_marker(&mut pattern, k.tick, State { kind: StateKind::Key, value: key });
            }
        }
    }
    pattern.sort_notes();
    song.patterns.push(pattern);
    Ok(song)
}

/// FL's File › Import › "MIDI file...": the file's notes into a new pattern of `song`.
pub fn import_into(song: &mut Song, path: &Path, options: &Options) -> Result<(), String> {
    let parsed = parse_file(path)?;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    midi_import::import_into(song, &parsed, options, &name)
}

/// All notes in the file (tracks merged) into `channel`, starting at tick 0.
pub fn load_notes(path: &Path, channel: i32) -> Result<Vec<Note>, String> {
    let parsed = parse(&fs::read(path).map_err(|e| e.to_string())?)?;
    let mut notes = Vec::new();
    for track in parsed.tracks {
        for mut n in track {
            n.channel = channel;
            notes.push(n);
        }
    }
    notes.sort_by_key(|n| n.start);
    Ok(notes)
}

fn add_key_signatures(events: &mut Vec<Timed>, pattern: &Pattern, base: Option<Key>, end: i64) {
    for (tick, key) in keyregions::key_changes(pattern, base, end) {
        let (sharps, minor) = keyregions::midi_signature(key);
        push_key_signature(events, tick, sharps, minor != 0);
        push_text_meta(events, tick, 0x06, &keyregions::midi_key_text(key));
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::safe_write::replace_with_data(path, bytes)
}

#[derive(Default)]
struct SongTimeMap {
    tempos: Vec<(i64, f64)>,
    signatures: Vec<(i64, (i32, i32))>,
}

fn write_midi(song: &Song, pattern_index: i32, path: &Path, map: Option<&SongTimeMap>) -> Result<(), String> {
    let pattern = song.patterns.get(pattern_index as usize).ok_or_else(|| "pattern does not exist".to_string())?;
    let mut by_channel: BTreeMap<i32, Vec<Timed>> = BTreeMap::new();
    for n in notechance::realised(pattern.notes.vec(), song.chance_seed, 0, 0) {
        let events = by_channel.entry(n.channel).or_default();
        if events.is_empty() {
            let name = song
                .channels
                .get(n.channel.max(0) as usize)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "Channel".to_string());
            push_text(events, 0, &name);
        }
        push_note(events, &n);
    }

    let mut tempo = Vec::new();
    push_tempo(&mut tempo, 0, song.bpm);
    push_time_signature(&mut tempo, 0, song.beats_per_bar, meter_unit(song.beat_unit));
    if let Some(map) = map {
        for (tick, bpm) in &map.tempos {
            push_tempo(&mut tempo, *tick, *bpm);
        }
        for (tick, (num, den)) in &map.signatures {
            push_time_signature(&mut tempo, *tick, *num, meter_unit(*den));
        }
    }
    add_key_signatures(&mut tempo, pattern, keyregions::project_key_get(song), pattern.effective_length(song.meter()));

    let mut tracks: Vec<Vec<Timed>> = vec![tempo];
    tracks.extend(by_channel.into_values());
    let bytes = write_smf(&mut tracks);
    write_file(path, &bytes).map_err(|why| {
        format!(
            "Not written: {why}. {} was not changed.",
            path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        )
    })
}

/// One track per channel with notes in the pattern. Song tempo at the start.
pub fn save_pattern(song: &Song, pattern: i32, path: &Path) -> Result<(), String> {
    write_midi(song, pattern, path, None)
}

/// The arrangement's notes (every pattern clip as it plays in the Playlist), one track per channel; in
/// pattern mode or with an empty Playlist, the current pattern. Tempo and time signature at the start.
pub fn save_song(song: &Song, path: &Path) -> Result<(), String> {
    let mut flat = Song::default();
    flat.bpm = song.bpm;
    flat.beats_per_bar = song.beats_per_bar;
    flat.beat_unit = song.beat_unit;
    flat.channels = song.channels.clone();
    flat.chance_seed = song.chance_seed;
    flat.scale_highlight = song.scale_highlight.clone();
    let notes = midi_export_notes(song);
    flat.patterns.push(Pattern { notes: lynx_core::cowvector::CowVector::from_vec(notes), markers: keyregions::song_key_markers(song), ..Default::default() });
    let mut map = SongTimeMap::default();
    if song.mode == PlayMode::Song {
        let mut end = 0i64;
        for n in flat.patterns[0].notes.iter() {
            end = end.max(n.start + n.length);
        }
        for c in song.playlist.iter() {
            end = end.max(c.end());
        }
        if tempomap::active(song) {
            let mut last = song.bpm;
            let mut t = 0i64;
            while t <= end {
                let bpm = tempomap::tempo_at(song, t as f64);
                if (bpm - last).abs() >= 0.005 {
                    if t == 0 {
                        flat.bpm = bpm;
                    } else {
                        map.tempos.push((t, bpm));
                    }
                    last = bpm;
                }
                t += PPQ / 8;
            }
        }
        for m in song.markers_ref() {
            if m.is_signature() && m.tick > 0 && m.numerator > 0 && m.denominator > 0 {
                map.signatures.push((m.tick, (m.numerator, m.denominator)));
            }
        }
    }
    write_midi(&flat, 0, path, Some(&map))
}

/// The arrangement flattened into notes, as the MIDI export plays them: every pattern clip's part of the
/// pattern (cut at its end), muted clips and notes left out; the current pattern when nothing plays.
pub fn midi_export_notes(song: &Song) -> Vec<Note> {
    let expanded;
    let song = if patternblocks::active(song) {
        let mut copy = song.clone();
        patternblocks::expand_song(&mut copy);
        expanded = copy;
        &expanded
    } else {
        song
    };
    let track_muted = |track: i32| {
        track >= 0
            && (track as usize) < song.playlist_tracks.len()
            && song.playlist_tracks[track as usize].muted
    };
    let mut out = Vec::new();
    if song.mode == PlayMode::Song {
        for (clip_index, c) in song.playlist.iter().enumerate() {
            if c.kind != ClipKind::Pattern
                || c.muted
                || c.length <= 0
                || track_muted(c.track)
                || c.pattern < 0
                || c.pattern as usize >= song.patterns.len()
            {
                continue;
            }
            let pattern = &song.patterns[c.pattern as usize];
            let period = pattern.effective_length(song.meter()).max(1);
            let repeats = stretched_clips_loop() && c.offset + c.length > period;
            let stops_at = pattern_clip_stops_at(song, clip_index, None);
            let first_pass = if repeats { c.offset / period } else { 0 };
            let last_pass = if repeats { (c.offset + c.length - 1) / period } else { 0 };
            for pass in first_pass..=last_pass {
                for n in pattern.notes.iter() {
                    if repeats && n.start >= period {
                        continue;
                    }
                    let at = n.start + if repeats { pass * period } else { 0 };
                    if n.muted || at < c.offset || at >= c.offset + c.length {
                        continue;
                    }
                    let mut n = n.clone();
                    n.start = c.start + (at - c.offset);
                    if n.start >= stops_at {
                        continue;
                    }
                    n.length = n.length.min(c.end() - n.start).max(1);
                    out.push(n);
                }
            }
        }
    }
    if out.is_empty()
        && (song.mode != PlayMode::Song
            || !song.playlist.iter().any(|c| c.kind == ClipKind::Pattern))
    {
        if let Some(p) = song.patterns.get(song.current_pattern.max(0) as usize) {
            if song.current_pattern >= 0 {
                out.extend(p.notes.iter().filter(|n| !n.muted).cloned());
            }
        }
    }
    out.sort_by_key(|n| n.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(start: i64, key: i32, length: i64, colour: i32) -> Note {
        Note { start, key, length, colour, velocity: 0.5, ..Default::default() }
    }

    #[test]
    fn notes_round_trip_through_a_file() {
        let song = Song::default();
        let notes = vec![note(0, 60, 480, 0), note(960, 64, 240, 3), note(480, 62, 0, 1)];
        let bytes = write_notes(&song, &notes, "Lead");
        let parsed = parse_bytes(&bytes).unwrap();
        assert_eq!(parsed.track_names.len(), 2);
        assert_eq!(parsed.track_names[1], "Lead");
        let note_events: Vec<_> = parsed.events.iter().filter(|e| e.status & 0xf0 == 0x90).collect();
        assert_eq!(note_events.len(), 3);
        assert_eq!(note_events[0].tick, 0);
        assert_eq!(note_events[0].data1, 60);
        // the zero-length note still gets a note off after its on
        let offs: Vec<_> = parsed.events.iter().filter(|e| e.status & 0xf0 == 0x80).collect();
        assert_eq!(offs.len(), 3);
        assert!(offs.iter().any(|o| o.data1 == 62 && o.tick == 481));
    }

    #[test]
    fn a_project_has_a_channel_and_a_pattern_per_track() {
        let song = Song::default();
        let bytes = write_notes(&song, &[note(0, 60, 960, 0)], "Track 1");
        let file = std::env::temp_dir().join(format!("lynx-midi-{}-a.mid", std::process::id()));
        std::fs::write(&file, &bytes).unwrap();
        let loaded = load_song(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!(loaded.channels.size(), 1);
        assert_eq!(loaded.patterns.len(), 1);
        assert_eq!(loaded.patterns[0].notes.size(), 1);
        assert_eq!(loaded.channels.get(0).unwrap().name, "Track 1");
        assert_eq!(loaded.patterns[0].notes.get(0).unwrap().length, 960);
    }

    #[test]
    fn tempos_and_time_signatures_are_read() {
        let mut tempo = Vec::new();
        push_tempo(&mut tempo, 0, 140.0);
        push_time_signature(&mut tempo, 0, 3, 4);
        push_tempo(&mut tempo, 960, 70.0);
        let seq = vec![(0, vec![0x90, 60, 100]), (960, vec![0x80, 60, 0])];
        let mut tracks = [tempo, seq];
        let bytes = write_smf(&mut tracks);
        let parsed = parse_bytes(&bytes).unwrap();
        assert_eq!(parsed.numerator, 3);
        assert_eq!(parsed.denominator, 4);
        assert_eq!(parsed.bpm, 140.0);
        assert_eq!(parsed.tempos.len(), 2);
        assert_eq!(parsed.tempos[1].tick, 960);
        assert!((tempo_from_value(parsed.tempos[1].value) - 70.0).abs() < 0.01);
    }

    #[test]
    fn key_signatures_and_text_scale_markers_are_read() {
        let mut track = Vec::new();
        push_key_signature(&mut track, 0, 2, false); // D major
        push_text_meta(&mut track, 0, 0x06, &keyregions::midi_key_text(Key { root: 2, fl_scale: keyregions::minor_scale() }));
        let bytes = write_smf(&mut [track]);
        let parsed = parse_bytes(&bytes).unwrap();
        assert_eq!(parsed.keys.len(), 1); // the text wins at the same tick
        assert_eq!(parsed.keys[0].fl_scale, keyregions::minor_scale());
    }

    #[test]
    fn running_status_and_unknown_chunks_are_handled() {
        // header + an unknown chunk + one track with running status
        let track = vec![
            0, 0x90, 60, 100, // note on
            120, 62, 90, // running status: another note on
            120, 60, 0, // running status: note off
            0, 62, 0,
            0, 0xff, 0x2f, 0,
        ];
        let mut data = Vec::new();
        data.extend_from_slice(b"MThd");
        data.extend_from_slice(&6u32.to_be_bytes());
        data.extend_from_slice(&[0, 0, 0, 1, 3, 0xc0]); // format 0, 1 track, 960 ppq
        data.extend_from_slice(b"XFIH");
        data.extend_from_slice(&4u32.to_be_bytes());
        data.extend_from_slice(&[0; 4]);
        data.extend_from_slice(b"MTrk");
        data.extend_from_slice(&(track.len() as u32).to_be_bytes());
        data.extend_from_slice(&track);
        let parsed = parse_bytes(&data).unwrap();
        assert_eq!(parsed.track_names.len(), 1);
        let ons: Vec<_> = parsed.events.iter().filter(|e| e.status & 0xf0 == 0x90 && e.data2 > 0).collect();
        assert_eq!(ons.len(), 2);
        assert_eq!(ons[1].tick, 120);
    }

    #[test]
    fn smpte_files_convert_through_seconds() {
        let track = vec![0, 0x90, 60, 100, 120, 0x80, 60, 0, 0, 0xff, 0x2f, 0];
        let mut data = Vec::new();
        data.extend_from_slice(b"MThd");
        data.extend_from_slice(&6u32.to_be_bytes());
        data.extend_from_slice(&[0, 0, 0, 1]);
        data.extend_from_slice(&[0xe8, 40]); // 24 fps, 40 ticks per frame
        data.extend_from_slice(b"MTrk");
        data.extend_from_slice(&(track.len() as u32).to_be_bytes());
        data.extend_from_slice(&track);
        let parsed = parse_bytes(&data).unwrap();
        // 120 ticks at 24*40 ticks/s = 0.125 s, at 120 bpm = 240 ticks
        assert_eq!(parsed.bpm, 120.0);
        assert_eq!(parsed.events[0].tick, 0);
        assert_eq!(parsed.events[1].tick, 240);
    }

    #[test]
    fn empty_and_broken_files_are_errors() {
        assert!(parse_bytes(b"").is_err());
        assert!(parse_bytes(b"RIFF....WAVE").is_err());
        let mut data = Vec::new();
        data.extend_from_slice(b"MThd");
        data.extend_from_slice(&6u32.to_be_bytes());
        data.extend_from_slice(&[0, 0, 0, 1, 3, 0xc0]);
        data.extend_from_slice(b"MTrk");
        data.extend_from_slice(&4u32.to_be_bytes());
        data.extend_from_slice(&[0, 0xff, 0x2f, 0]);
        assert!(parse(&data).is_err()); // no notes
        assert!(parse_bytes(&data).is_ok()); // but a valid file
    }

    #[test]
    fn save_pattern_and_song_write_what_plays() {
        let dir = std::env::temp_dir().join(format!("lynx-midi-{}-b", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut song = Song::default();
        song.channels.push(ChannelDef { name: "Bass".into(), ..Default::default() });
        let mut pattern = Pattern::default();
        pattern.notes.push(note(0, 40, 480, 0));
        pattern.notes.push(Note { muted: true, ..note(480, 41, 480, 0) });
        song.patterns.push(pattern);
        let file = dir.join("pattern.mid");
        save_pattern(&song, 0, &file).unwrap();
        let parsed = parse_bytes(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(parsed.track_names[1], "Bass");
        let ons = parsed.events.iter().filter(|e| e.status & 0xf0 == 0x90 && e.data2 > 0).count();
        assert_eq!(ons, 2); // the pattern export writes every realised note
        assert!(save_pattern(&song, 3, &file).is_err());
        let song_file = dir.join("song.mid");
        save_song(&song, &song_file).unwrap();
        let exported = parse_bytes(&std::fs::read(&song_file).unwrap()).unwrap();
        let ons = exported.events.iter().filter(|e| e.status & 0xf0 == 0x90 && e.data2 > 0).count();
        assert_eq!(ons, 1); // the song export plays: the muted note is left out
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_arrangement_export_cuts_clips() {
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        let mut pattern = Pattern::default();
        pattern.notes.push(note(0, 60, 960, 0));
        pattern.notes.push(note(1200, 62, 960, 0));
        song.patterns.push(pattern);
        let mut clip = lynx_core::song::clip::Clip { kind: ClipKind::Pattern, pattern: 0, start: 960, length: 960, ..Default::default() };
        clip.track = 0;
        song.playlist.push(clip);
        let notes = midi_export_notes(&song);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].start, 960);
    }

    #[test]
    fn a_failed_write_leaves_the_file_alone() {
        let dir = std::env::temp_dir().join(format!("lynx-midi-{}-c", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("missing.mid");
        let mut song = Song::default();
        song.patterns.push(Pattern::default());
        let err = save_pattern(&song, 0, &file).unwrap_err();
        assert!(err.contains("can't be written") || err.contains("Not written"));
        assert!(!file.exists());
    }
}
