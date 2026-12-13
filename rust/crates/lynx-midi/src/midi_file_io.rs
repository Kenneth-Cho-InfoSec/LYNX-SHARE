//! MIDI files (.mid): import as a project, import notes into a channel, and export patterns.
//! Port of `engine/MidiFileIo.{h,cpp}` on a self-contained Standard MIDI File reader/writer
//! (variable-length quantities, running status, meta events, tempo map, track names, pitch
//! bend, program changes), instead of JUCE's.

use std::collections::BTreeMap;
use std::path::Path;

use lynx_core::song::automation::{tempo_from_value, value_from_tempo};
use lynx_core::song::channel::{ChannelDef, InstrumentKind};
use lynx_core::song::clip::{stretched_clips_loop, ClipKind};
use lynx_core::song::meter::{meter_unit, PPQ, TICKS_PER_STEP};
use lynx_core::song::note::Note;
use lynx_core::song::notechance;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::patternblocks;
use lynx_core::song::project::PlayMode;
use lynx_core::song::scheduler::pattern_clip_stops_at;
use lynx_core::song::song::Song;
use lynx_core::song::tempomap;

use crate::keyregions::{self, Key, State, StateKind};
use crate::midi_import::{self, KeyChange, ParsedMidi, RawEvent};

// --- Standard MIDI File reader ------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Division {
    Ppq(i64),
    Smpte { fps: f64, ticks_per_frame: f64 },
}

#[derive(Clone, Debug, PartialEq)]
enum Meta {
    Tempo(u32),
    TimeSignature { numerator: i32, denominator: i32 },
    KeySignature { sharps: i32, minor: bool },
    TrackName(String),
    Marker(String),
    Text { kind: u8, text: String },
    Other,
}

#[derive(Clone, Debug, PartialEq)]
struct TrackEvent {
    tick: i64,
    status: u8,
    data1: u8,
    data2: u8,
    meta: Option<Meta>,
}

#[derive(Clone, Debug, PartialEq)]
struct SmfTrack {
    events: Vec<TrackEvent>,
}

#[derive(Clone, Debug, PartialEq)]
struct Smf {
    division: Division,
    tracks: Vec<SmfTrack>,
    // SMPTE only: (seconds, seconds per quarter note) of every Set Tempo, in time order
    smpte_tempos: Vec<(f64, f64)>,
}

impl Smf {
    fn to_lynx(&self, tick: i64) -> i64 {
        match self.division {
            Division::Ppq(p) => (tick as f64 * PPQ as f64 / p as f64).round() as i64,
            Division::Smpte { fps, ticks_per_frame } => {
                // SMPTE ticks are absolute time: to seconds, then to quarter-note ticks through the file's tempos
                let seconds = tick as f64 / (fps * ticks_per_frame);
                let mut lynx = 0.0;
                let mut last = 0.0;
                let mut seconds_per_quarter = 0.5; // JUCE's default: 120 BPM
                for (at, spq) in &self.smpte_tempos {
                    if *at >= seconds {
                        break;
                    }
                    lynx += (at - last) * PPQ as f64 / seconds_per_quarter;
                    last = *at;
                    seconds_per_quarter = *spq;
                }
                lynx += (seconds - last) * PPQ as f64 / seconds_per_quarter;
                lynx.round() as i64
            }
        }
    }
}

fn be16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]))
}

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes([*data.get(at)?, *data.get(at + 1)?, *data.get(at + 2)?, *data.get(at + 3)?]))
}

fn read_vlq(data: &[u8], mut at: usize) -> Option<(u32, usize)> {
    let start = at;
    let mut value: u32 = 0;
    for _ in 0..8 {
        let b = *data.get(at)?;
        at += 1;
        value = value.checked_mul(128)?.checked_add((b & 0x7F) as u32)?;
        if b & 0x80 == 0 {
            return Some((value, at - start));
        }
    }
    None // too long
}

fn utf8(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

fn parse_meta(kind: u8, payload: &[u8]) -> Meta {
    match kind {
        0x51 if payload.len() >= 3 => {
            Meta::Tempo(((payload[0] as u32) << 16) | ((payload[1] as u32) << 8) | payload[2] as u32)
        }
        0x58 if payload.len() >= 2 => {
            let denominator = if payload[1] < 31 { 1i32 << payload[1] } else { 4 };
            Meta::TimeSignature { numerator: payload[0] as i32, denominator }
        }
        0x59 if payload.len() >= 2 => Meta::KeySignature { sharps: payload[0] as i8 as i32, minor: payload[1] != 0 },
        0x03 => Meta::TrackName(utf8(payload)),
        0x06 => Meta::Marker(utf8(payload)),
        0x01 | 0x02 | 0x04 | 0x05 | 0x07 | 0x08 | 0x09 | 0x0A | 0x0B | 0x0C | 0x0D | 0x0E | 0x0F => Meta::Text { kind, text: utf8(payload) },
        _ => Meta::Other,
    }
}

fn parse_track(data: &[u8]) -> Option<Vec<TrackEvent>> {
    let mut events = Vec::new();
    let mut at = 0usize;
    let mut tick = 0i64;
    let mut running: Option<u8> = None;

    while at < data.len() {
        let (delta, n) = read_vlq(data, at)?;
        at += n;
        tick = tick.checked_add(delta as i64)?;
        let first = *data.get(at)?;
        let status;
        if first < 0x80 {
            status = running?;
        } else {
            status = first;
            at += 1;
            if status < 0xF0 {
                running = Some(status);
            }
        }

        let kind = status & 0xF0;
        let mut data1 = 0u8;
        let mut data2 = 0u8;
        let mut meta = None;

        match kind {
            0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => {
                data1 = *data.get(at)?;
                data2 = *data.get(at + 1)?;
                at += 2;
            }
            0xC0 | 0xD0 => {
                data1 = *data.get(at)?;
                at += 1;
            }
            _ => match status {
                0xFF => {
                    let meta_kind = *data.get(at)?;
                    data1 = meta_kind;
                    at += 1;
                    let (len, n) = read_vlq(data, at)?;
                    at += n;
                    let end = at.checked_add(len as usize)?;
                    let payload = data.get(at..end)?;
                    at = end;
                    meta = Some(parse_meta(meta_kind, payload));
                    if meta_kind == 0x2F {
                        events.push(TrackEvent { tick, status, data1: meta_kind, data2: 0, meta });
                        break; // end of track
                    }
                }
                0xF0 | 0xF7 => {
                    let (len, n) = read_vlq(data, at)?;
                    at = at.checked_add(n)?.checked_add(len as usize)?;
                    if at > data.len() {
                        return None;
                    }
                }
                0xF1 | 0xF3 => {
                    at = at.checked_add(1)?;
                }
                0xF2 => {
                    at = at.checked_add(2)?;
                }
                _ => {} // 0xF4..0xF6, real-time
            },
        }
        if at > data.len() {
            return None;
        }
        events.push(TrackEvent { tick, status, data1, data2, meta });
    }
    Some(events)
}

fn parse_smf(data: &[u8]) -> Option<Smf> {
    // (round 190rm: skip unknown chunks; a RIFF / RMID wrapper holds MThd within its first words)
    let head = if data.starts_with(b"RIFF") {
        (4..=36).step_by(4).find(|&at| data.get(at..at + 4) == Some(b"MThd".as_slice())).unwrap_or(0)
    } else {
        0
    };
    if data.get(head..head + 4) != Some(b"MThd".as_slice()) {
        return None;
    }
    let header_len = be32(data, head + 4)? as usize;
    if header_len < 6 {
        return None;
    }
    let header_end = head.checked_add(8)?.checked_add(header_len)?;
    if header_end > data.len() {
        return None;
    }
    let track_count = be16(data, head + 10)? as usize;
    let division_raw = be16(data, head + 12)?;
    let division = if division_raw & 0x8000 != 0 {
        let fps = 256 - ((division_raw >> 8) & 0xFF) as i32;
        let ticks_per_frame = (division_raw & 0xFF) as i32;
        if fps <= 0 || ticks_per_frame <= 0 {
            return None;
        }
        Division::Smpte { fps: fps as f64, ticks_per_frame: ticks_per_frame as f64 }
    } else {
        if division_raw == 0 {
            return None;
        }
        Division::Ppq(division_raw as i64)
    };

    let mut tracks = Vec::new();
    let mut at = header_end;
    while at + 8 <= data.len() {
        let id = data.get(at..at + 4)?;
        let size = be32(data, at + 4)? as usize;
        let end = at.checked_add(8)?.checked_add(size)?;
        if end > data.len() {
            return None;
        }
        if id == b"MTrk".as_slice() {
            tracks.push(SmfTrack { events: parse_track(data.get(at + 8..end)?)? });
        }
        at = end;
    }
    // JUCE's reader counts the header's tracks and wants the data used up exactly (RIFF
    // chunks may leave a pad byte)
    let riff_padding = head > 0 && data[at..].iter().all(|b| *b == 0);
    if (at != data.len() && !riff_padding) || tracks.len() != track_count {
        return None;
    }
    let mut smpte_tempos: Vec<(f64, f64)> = Vec::new();
    if let Division::Smpte { fps, ticks_per_frame } = division {
        for track in &tracks {
            for e in &track.events {
                if let Some(Meta::Tempo(us)) = e.meta {
                    if us > 0 {
                        smpte_tempos.push((e.tick as f64 / (fps * ticks_per_frame), us as f64 / 1_000_000.0));
                    }
                }
            }
        }
        smpte_tempos.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)); // stable
    }
    Some(Smf { division, tracks, smpte_tempos })
}

fn is_note_on(e: &TrackEvent) -> bool {
    (e.status & 0xF0) == 0x90 && e.data2 > 0
}

fn is_note_off(e: &TrackEvent) -> bool {
    (e.status & 0xF0) == 0x80 || ((e.status & 0xF0) == 0x90 && e.data2 == 0)
}

// JUCE MidiFile::readFrom's track preparation (createMatchingNoteOffs = true): sort, put note ons
// after the note offs of the same key at their timestamp, then match pairs (inserting a note off
// before a second note on of a key still sounding).
fn prepare_sequence(mut events: Vec<TrackEvent>) -> Vec<TrackEvent> {
    events.sort_by_key(|e| e.tick); // stable

    // JUCE's reorderNoteOnsAfterNoteOffs, per timestamp group
    let mut start = 0;
    while start < events.len() {
        let tick = events[start].tick;
        let end = start + events[start..].iter().take_while(|e| e.tick == tick).count();
        let mut it = start;
        while it < end {
            let Some(first_on) = (it..end).find(|&i| is_note_on(&events[i])) else { break };
            let channel = events[first_on].status & 0x0F;
            let note = events[first_on].data1;
            let Some(last_off) = (first_on..end)
                .rev()
                .find(|&i| (events[i].status & 0x0F) == channel && events[i].data1 == note && is_note_off(&events[i]))
            else {
                break;
            };
            events.swap(first_on, last_off);
            it = first_on + 1;
        }
        start = end;
    }

    // JUCE's updateMatchedPairs
    let mut i = 0;
    while i < events.len() {
        if is_note_on(&events[i]) {
            let channel = events[i].status & 0x0F;
            let note = events[i].data1;
            let mut j = i + 1;
            while j < events.len() {
                if (events[j].status & 0x0F) == channel && events[j].data1 == note {
                    if is_note_off(&events[j]) {
                        break;
                    }
                    if is_note_on(&events[j]) {
                        let tick = events[j].tick;
                        events.insert(j, TrackEvent { tick, status: 0x80 | channel, data1: note, data2: 0, meta: None });
                        break;
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }
    events
}

fn collect_tempos(smf: &Smf) -> Vec<lynx_core::song::automation::PatternEvent> {
    let mut out = Vec::new();
    for track in &smf.tracks {
        for e in &track.events {
            if let Some(Meta::Tempo(us)) = e.meta {
                let seconds = us as f64 / 1_000_000.0;
                if seconds > 0.0 {
                    out.push(lynx_core::song::automation::PatternEvent {
                        tick: smf.to_lynx(e.tick),
                        value: value_from_tempo(midi_import::midi_tempo_bpm(seconds)),
                    });
                }
            }
        }
    }
    out.sort_by_key(|e| e.tick); // stable
    out
}

fn collect_keys(smf: &Smf) -> Vec<KeyChange> {
    let mut signatures: Vec<(i64, Key)> = Vec::new();
    let mut texts: Vec<(i64, Key)> = Vec::new();
    for track in &smf.tracks {
        for e in &track.events {
            match &e.meta {
                Some(Meta::KeySignature { sharps, minor }) => {
                    signatures.push((smf.to_lynx(e.tick), keyregions::key_from_midi_signature(*sharps, *minor)));
                }
                Some(Meta::Marker(text)) => {
                    if let Some(key) = keyregions::key_from_midi_text(text) {
                        texts.push((smf.to_lynx(e.tick), key));
                    }
                }
                _ => {}
            }
        }
    }
    for (tick, key) in texts {
        signatures.retain(|s| s.0 != tick);
        signatures.push((tick, key));
    }
    signatures.sort_by_key(|s| s.0); // stable
    signatures.into_iter().map(|(tick, k)| KeyChange { tick, root: k.root, fl_scale: k.fl_scale }).collect()
}

fn bpm_of(tempos: &[lynx_core::song::automation::PatternEvent]) -> f64 {
    tempos.first().map_or(120.0, |t| tempo_from_value(t.value).round_ties_even())
}

pub fn parse_bytes(data: &[u8]) -> Result<ParsedMidi, String> {
    let smf = parse_smf(data).ok_or_else(|| "not a valid MIDI file".to_string())?;
    let mut out = ParsedMidi::default();
    for (t, track) in smf.tracks.iter().enumerate() {
        let mut name = String::new();
        let events = prepare_sequence(track.events.clone());
        for e in &events {
            match &e.meta {
                Some(Meta::Tempo(_)) => continue,
                Some(Meta::TimeSignature { numerator, denominator }) => {
                    if out.numerator == 0 && *numerator > 0 && *denominator > 0 {
                        out.numerator = *numerator;
                        out.denominator = *denominator;
                    }
                }
                Some(Meta::TrackName(n)) => {
                    if name.is_empty() {
                        name = n.clone();
                    }
                }
                _ => {
                    let kind = e.status & 0xF0;
                    if matches!(kind, 0x80 | 0x90 | 0xB0 | 0xE0 | 0xC0) {
                        out.events.push(RawEvent {
                            track: t as i32,
                            tick: smf.to_lynx(e.tick),
                            status: e.status,
                            data1: e.data1,
                            data2: e.data2,
                        });
                    }
                }
            }
        }
        out.track_names.push(name);
    }
    out.tempos = collect_tempos(&smf);
    out.keys = collect_keys(&smf);
    out.bpm = bpm_of(&out.tempos);
    Ok(out)
}

pub fn parse_file(path: impl AsRef<Path>) -> Result<ParsedMidi, String> {
    let data = std::fs::read(path).map_err(|_| "not a valid MIDI file".to_string())?;
    parse_bytes(&data)
}

// --- notes of a file (project import / piano roll) -----------------------------------------------

struct ParsedNotes {
    tracks: Vec<Vec<Note>>,
    names: Vec<String>,
    midi_channels: Vec<Vec<i32>>,
    bpm: f64,
    numerator: i32,
    denominator: i32,
    tempos: Vec<lynx_core::song::automation::PatternEvent>,
    keys: Vec<KeyChange>,
}

fn parse_notes(data: &[u8]) -> Result<ParsedNotes, String> {
    let smf = parse_smf(data).ok_or_else(|| "not a valid MIDI file".to_string())?;
    let mut out = ParsedNotes {
        tracks: Vec::new(),
        names: Vec::new(),
        midi_channels: Vec::new(),
        bpm: 120.0,
        numerator: 0,
        denominator: 4,
        tempos: Vec::new(),
        keys: Vec::new(),
    };

    for track in &smf.tracks {
        let mut notes: Vec<Note> = Vec::new();
        let mut channels: Vec<i32> = Vec::new();
        let mut name = String::new();
        let events = prepare_sequence(track.events.clone());

        for (i, e) in events.iter().enumerate() {
            match &e.meta {
                Some(Meta::Tempo(_)) => continue,
                Some(Meta::TimeSignature { numerator, denominator }) => {
                    if out.numerator == 0 && *numerator > 0 && *denominator > 0 {
                        out.numerator = *numerator;
                        out.denominator = *denominator;
                    }
                    continue;
                }
                Some(Meta::TrackName(n)) => {
                    if name.is_empty() {
                        name = n.clone();
                    }
                    continue;
                }
                _ => {}
            }
            let kind = e.status & 0xF0;
            let channel = e.status & 0x0F;
            if kind == 0x90 && e.data2 > 0 {
                // JUCE's updateMatchedPairs: the first later event of the same key and channel, a note off
                // or another note on (which JUCE takes as a synthetic note off at its own timestamp)
                let start = smf.to_lynx(e.tick);
                let mut end = start + TICKS_PER_STEP;
                for later in events.iter().skip(i + 1) {
                    let later_kind = later.status & 0xF0;
                    if (later.status & 0x0F) != channel || later.data1 != e.data1 {
                        continue;
                    }
                    let is_off = later_kind == 0x80 || (later_kind == 0x90 && later.data2 == 0);
                    let is_on = later_kind == 0x90 && later.data2 > 0;
                    if is_off || is_on {
                        end = smf.to_lynx(later.tick);
                        break;
                    }
                }
                notes.push(Note {
                    start,
                    length: (end - start).max(1),
                    key: e.data1 as i32,
                    velocity: e.data2 as f32 / 127.0,
                    colour: (channel as i32).clamp(0, 15),
                    ..Default::default()
                });
                channels.push(channel as i32);
            }
        }

        if !notes.is_empty() {
            out.tracks.push(notes);
            out.names.push(name);
            out.midi_channels.push(channels);
        }
    }

    out.tempos = collect_tempos(&smf);
    out.keys = collect_keys(&smf);
    out.bpm = bpm_of(&out.tempos);

    if out.tracks.is_empty() {
        return Err("the file has no notes".to_string());
    }
    Ok(out)
}

// --- Standard MIDI File writer ------------------------------------------------------------------

#[derive(Clone, Debug)]
struct OutEvent {
    tick: i64,
    order: u8, // meta 0, note off 1, note on 2 (at the same tick)
    bytes: Vec<u8>,
}

fn write_vlq(out: &mut Vec<u8>, mut value: u32) {
    let mut buffer = [0u8; 5];
    let mut n = 1;
    buffer[4] = (value & 0x7F) as u8;
    value >>= 7;
    while value > 0 {
        n += 1;
        buffer[5 - n] = ((value & 0x7F) | 0x80) as u8;
        value >>= 7;
    }
    out.extend_from_slice(&buffer[5 - n..]);
}

fn write_track(events: &mut [OutEvent]) -> Vec<u8> {
    events.sort_by_key(|e| (e.tick, e.order)); // stable
    let mut out = Vec::new();
    let mut last = 0i64;
    for e in events {
        write_vlq(&mut out, (e.tick - last).clamp(0, 0x0FFF_FFFF) as u32);
        out.extend_from_slice(&e.bytes);
        last = e.tick;
    }
    write_vlq(&mut out, 0);
    out.extend_from_slice(&[0xFF, 0x2F, 0x00]);
    out
}

fn build_smf(tracks: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    out.extend_from_slice(&6u32.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // format 1
    out.extend_from_slice(&(tracks.len() as u16).to_be_bytes());
    out.extend_from_slice(&(PPQ as u16).to_be_bytes());
    for t in tracks {
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(t.len() as u32).to_be_bytes());
        out.extend_from_slice(&t);
    }
    out
}

fn meta(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, kind];
    write_vlq(&mut out, payload.len() as u32);
    out.extend_from_slice(payload);
    out
}

fn text_meta(kind: u8, text: &str) -> Vec<u8> {
    meta(kind, text.as_bytes())
}

fn tempo_meta(bpm: f64) -> Vec<u8> {
    let micros = (60_000_000.0 / if bpm > 0.0 { bpm } else { 120.0 }).round().clamp(0.0, 0x00FF_FFFF as f64) as u32;
    meta(0x51, &[(micros >> 16) as u8, (micros >> 8) as u8, micros as u8])
}

fn time_signature_meta(numerator: i32, denominator: i32) -> Vec<u8> {
    let den = meter_unit(denominator).max(1);
    let power = den.trailing_zeros() as u8;
    meta(0x58, &[numerator as u8, power, 1, 96])
}

fn key_signature_meta(sharps: i32, minor: bool) -> Vec<u8> {
    meta(0x59, &[(sharps.clamp(-7, 7) as i8) as u8, minor as u8])
}

fn note_bytes(status: u8, key: i32, velocity: u8) -> Vec<u8> {
    vec![status, (key & 0x7F) as u8, velocity & 0x7F]
}

fn velocity_of(velocity: f32) -> u8 {
    ((velocity * 127.0).round() as i32).clamp(1, 127) as u8
}

fn midi_channel_of(colour: i32) -> u8 {
    (colour + 1).clamp(1, 16) as u8
}

pub fn write_notes(song: &Song, notes: &[Note], track_name: &str) -> Vec<u8> {
    let mut tempo_events = Vec::new();
    tempo_events.push(OutEvent { tick: 0, order: 0, bytes: tempo_meta(song.bpm.max(1.0)) });
    tempo_events.push(OutEvent { tick: 0, order: 0, bytes: time_signature_meta(song.beats_per_bar.max(1), song.beat_unit) });

    let mut note_events = Vec::new();
    note_events.push(OutEvent { tick: 0, order: 0, bytes: text_meta(3, track_name) });
    for n in notechance::realised(notes, song.chance_seed, 0, 0) {
        if n.muted {
            continue;
        }
        let channel = midi_channel_of(n.colour);
        let velocity = velocity_of(n.velocity);
        note_events.push(OutEvent { tick: n.start, order: 2, bytes: note_bytes(0x90 | (channel - 1), n.key, velocity) });
        note_events.push(OutEvent {
            tick: n.start + n.length.max(1),
            order: 1,
            bytes: note_bytes(0x80 | (channel - 1), n.key, 0),
        });
    }
    build_smf(vec![write_track(&mut tempo_events), write_track(&mut note_events)])
}

struct SongTimeMap {
    tempos: Vec<(i64, f64)>,
    signatures: Vec<(i64, (i32, i32))>,
}

fn write_midi(song: &Song, pattern_index: i32, map: Option<&SongTimeMap>) -> Result<Vec<u8>, String> {
    if pattern_index < 0 || pattern_index >= song.patterns.len() as i32 {
        return Err("pattern does not exist".to_string());
    }
    let pattern = &song.patterns[pattern_index as usize];
    let mut by_channel: BTreeMap<i32, Vec<OutEvent>> = BTreeMap::new();

    for n in notechance::realised(pattern.notes.as_slice(), song.chance_seed, 0, 0) {
        let events = by_channel.entry(n.channel).or_default();
        if events.is_empty() {
            let name = if n.channel >= 0 && n.channel < song.channels.size() as i32 {
                song.channels[n.channel as usize].name.clone()
            } else {
                "Channel".to_string()
            };
            events.push(OutEvent { tick: 0, order: 0, bytes: text_meta(3, &name) });
        }
        let channel = midi_channel_of(n.colour);
        let velocity = velocity_of(n.velocity);
        events.push(OutEvent { tick: n.start, order: 2, bytes: note_bytes(0x90 | (channel - 1), n.key, velocity) });
        events.push(OutEvent { tick: n.start + n.length.max(1), order: 1, bytes: note_bytes(0x80 | (channel - 1), n.key, 0) });
    }

    let mut tempo_events = Vec::new();
    tempo_events.push(OutEvent { tick: 0, order: 0, bytes: tempo_meta(song.bpm) });
    tempo_events.push(OutEvent { tick: 0, order: 0, bytes: time_signature_meta(song.beats_per_bar, song.beat_unit) });
    if let Some(map) = map {
        for (tick, bpm) in &map.tempos {
            tempo_events.push(OutEvent { tick: *tick, order: 0, bytes: tempo_meta(*bpm) });
        }
        for (tick, (num, den)) in &map.signatures {
            tempo_events.push(OutEvent { tick: *tick, order: 0, bytes: time_signature_meta(*num, *den) });
        }
    }
    for (tick, key) in keyregions::key_changes(pattern, keyregions::project_key_get(song), pattern.effective_length(song.meter())) {
        let (sharps, minor) = keyregions::midi_signature(key);
        tempo_events.push(OutEvent { tick, order: 0, bytes: key_signature_meta(sharps, minor != 0) });
        tempo_events.push(OutEvent { tick, order: 0, bytes: text_meta(6, &keyregions::midi_key_text(key)) });
    }

    let mut tracks = vec![write_track(&mut tempo_events)];
    for events in by_channel.values_mut() {
        tracks.push(write_track(events));
    }
    Ok(build_smf(tracks))
}

pub fn save_pattern(song: &Song, pattern: i32, path: impl AsRef<Path>) -> Result<(), String> {
    let path = path.as_ref();
    let bytes = write_midi(song, pattern, None)?;
    crate::safewrite::write_data(path, &bytes).map_err(|why| {
        format!("Not written: {}. {} was not changed.", why, path.file_name().and_then(|s| s.to_str()).unwrap_or("the file"))
    })
}

pub fn save_song(song: &Song, path: impl AsRef<Path>) -> Result<(), String> {
    let notes = midi_export_notes(song);
    let mut flat = Song::default();
    flat.bpm = song.bpm;
    flat.beats_per_bar = song.beats_per_bar;
    flat.beat_unit = song.beat_unit;
    flat.channels = song.channels.clone();
    flat.patterns.resize_with(1, Pattern::default);
    flat.patterns[0].notes = lynx_core::cowvector::CowVector::from_vec(notes);
    flat.scale_highlight = song.scale_highlight;
    flat.patterns[0].markers = keyregions::song_key_markers(song);

    let mut map = SongTimeMap { tempos: Vec::new(), signatures: Vec::new() };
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
    } else if song.current_pattern >= 0 && song.current_pattern < song.patterns.len() as i32 {
        // LYNX extra: in pattern mode the current pattern's Tempo lane is the tempo map too, so
        // an exported MIDI file imports back and exports to the same bytes.
        if let Some(lane) = tempomap::tempo_lane(&song.patterns[song.current_pattern as usize]) {
            for e in &lane.events {
                if e.tick > 0 {
                    map.tempos.push((e.tick, tempo_from_value(e.value)));
                }
            }
        }
    }
    let bytes = write_midi(&flat, 0, Some(&map))?;
    let path = path.as_ref();
    crate::safewrite::write_data(path, &bytes).map_err(|why| {
        format!("Not written: {}. {} was not changed.", why, path.file_name().and_then(|s| s.to_str()).unwrap_or("the file"))
    })
}

// --- project / channel import -------------------------------------------------------------------

pub fn load_song(path: impl AsRef<Path>) -> Result<Song, String> {
    let path = path.as_ref();
    let data = std::fs::read(path).map_err(|_| "not a valid MIDI file".to_string())?;
    let parsed = parse_notes(&data)?;

    let mut song = Song::default();
    song.bpm = parsed.bpm;
    if parsed.numerator > 0 && meter_unit(parsed.denominator) == parsed.denominator {
        song.beats_per_bar = parsed.numerator.clamp(1, 16);
        song.beat_unit = parsed.denominator;
    }
    song.mixer = lynx_core::cowvector::CowVector::from_vec(Song::default_mixer(16));
    let mut pattern = Pattern::default();
    pattern.name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("MIDI").to_string();

    for t in 0..parsed.tracks.len() {
        let mut c = ChannelDef::default();
        c.name = if parsed.names[t].is_empty() { format!("MIDI {}", t + 1) } else { parsed.names[t].clone() };
        c.instrument = InstrumentKind::Synth;
        c.mixer_track = song.claim_free_insert();
        c.volume = 0.6;
        song.channels.push(c);
        for n in &parsed.tracks[t] {
            let mut n = n.clone();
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
    song.current_pattern = 0;
    Ok(song)
}

pub fn load_notes(path: impl AsRef<Path>, channel: i32) -> Result<Vec<Note>, String> {
    let data = std::fs::read(path).map_err(|_| "not a valid MIDI file".to_string())?;
    let parsed = parse_notes(&data)?;
    let mut notes = Vec::new();
    for track in parsed.tracks {
        for mut n in track {
            n.channel = channel;
            notes.push(n);
        }
    }
    notes.sort_by_key(|n| n.start); // stable
    Ok(notes)
}

pub fn import_into(song: &mut Song, path: impl AsRef<Path>, options: &midi_import::Options) -> Result<(), String> {
    let path = path.as_ref();
    let parsed = parse_file(path)?;
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("MIDI");
    midi_import::import_into(song, &parsed, options, name)
}

// --- the arrangement's notes (File › Export › MIDI file) -----------------------------------------

pub fn midi_export_notes(song: &Song) -> Vec<Note> {
    let expanded;
    let song = if patternblocks::active(song) {
        expanded = {
            let mut s = song.clone();
            patternblocks::expand_song(&mut s);
            s
        };
        &expanded
    } else {
        song
    };

    let mut out = Vec::new();
    let track_muted = |track: i32| {
        track >= 0 && track < song.playlist_tracks.len() as i32 && song.playlist_tracks[track as usize].muted
    };

    if song.mode == PlayMode::Song {
        for (clip_index, c) in song.playlist.iter().enumerate() {
            if c.kind != ClipKind::Pattern || c.muted || c.length <= 0 || track_muted(c.track) || c.pattern < 0 || c.pattern >= song.patterns.len() as i32 {
                continue;
            }
            let pattern = &song.patterns[c.pattern as usize];
            let period = pattern.effective_length(song.meter()).max(1);
            let repeats = stretched_clips_loop() && c.offset + c.length > period;
            let stops_at = pattern_clip_stops_at(song, clip_index, None);
            let first = if repeats { c.offset / period } else { 0 };
            let last = if repeats { (c.offset + c.length - 1) / period } else { 0 };
            for pass in first..=last {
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
        && (song.mode != PlayMode::Song || !song.playlist.iter().any(|c| c.kind == ClipKind::Pattern))
        && song.current_pattern >= 0
        && song.current_pattern < song.patterns.len() as i32
    {
        for n in song.patterns[song.current_pattern as usize].notes.iter() {
            if !n.muted {
                out.push(n.clone());
            }
        }
    }

    out.sort_by_key(|n| n.start); // stable
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::cowvector::CowVector;
    use lynx_core::song::clip::Clip;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lynx_midi_{}_{}.mid", std::process::id(), name))
    }

    fn note(start: i64, length: i64, channel: i32, key: i32, velocity: f32, colour: i32) -> Note {
        Note { start, length, channel, key, velocity, colour, ..Default::default() }
    }

    #[test]
    fn parses_meta_running_status_and_channel_messages() {
        // 480 PPQ; note on then a running-status note on with velocity 0 (a note off)
        let mut track = vec![0x00, 0x90, 0x3C, 0x64, 0x83, 0x60, 0x3C, 0x00, 0x00, 0xFF, 0x2F, 0x00];
        let mut data = Vec::new();
        data.extend_from_slice(b"MThd");
        data.extend_from_slice(&6u32.to_be_bytes());
        data.extend_from_slice(&0u16.to_be_bytes());
        data.extend_from_slice(&1u16.to_be_bytes());
        data.extend_from_slice(&480u16.to_be_bytes());
        data.extend_from_slice(b"MTrk");
        data.extend_from_slice(&(track.len() as u32).to_be_bytes());
        data.append(&mut track);

        let parsed = parse_bytes(&data).unwrap();
        assert_eq!(parsed.events.len(), 2);
        assert_eq!(parsed.events[0].tick, 0);
        assert_eq!(parsed.events[1].tick, 960); // 480 file ticks at 480 PPQ
        assert_eq!(parsed.events[1].data2, 0);
        assert_eq!(parsed.track_names, vec![String::new()]);
    }

    fn smf_with_division(division: u16, track: Vec<u8>) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&division.to_be_bytes());
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }

    #[test]
    fn overlapping_same_key_notes_pair_as_juce() {
        let mut events = vec![
            OutEvent { tick: 0, order: 2, bytes: note_bytes(0x90, 60, 100) },
            OutEvent { tick: 100, order: 2, bytes: note_bytes(0x90, 60, 100) },
            OutEvent { tick: 200, order: 1, bytes: note_bytes(0x80, 60, 0) },
            OutEvent { tick: 300, order: 1, bytes: note_bytes(0x80, 60, 0) },
        ];
        let data = smf_with_division(PPQ as u16, write_track(&mut events));
        let parsed = parse_notes(&data).unwrap();
        let notes = &parsed.tracks[0];
        assert_eq!(notes.len(), 2);
        // the second note on is the first one's end (JUCE's synthetic note off), not the first note off
        assert_eq!((notes[0].start, notes[0].length), (0, 100));
        assert_eq!((notes[1].start, notes[1].length), (100, 100));
    }

    #[test]
    fn same_tick_note_offs_are_moved_before_note_ons() {
        // at tick 100 the file has the note on before the note off
        let mut events = vec![
            OutEvent { tick: 0, order: 2, bytes: note_bytes(0x90, 60, 100) },
            OutEvent { tick: 100, order: 2, bytes: note_bytes(0x90, 60, 100) },
            OutEvent { tick: 100, order: 1, bytes: note_bytes(0x80, 60, 0) },
        ];
        let data = smf_with_division(PPQ as u16, write_track(&mut events));
        let parsed = parse_notes(&data).unwrap();
        let notes = &parsed.tracks[0];
        assert_eq!(notes.len(), 2);
        // the first note ends at the note off (100), the second has no off and keeps a step
        assert_eq!((notes[0].start, notes[0].length), (0, 100));
        assert_eq!((notes[1].start, notes[1].length), (100, TICKS_PER_STEP));
    }

    #[test]
    fn a_second_note_on_gets_a_synthetic_note_off() {
        let mut events = vec![
            OutEvent { tick: 0, order: 2, bytes: note_bytes(0x90, 60, 100) },
            OutEvent { tick: 100, order: 2, bytes: note_bytes(0x90, 60, 100) },
            OutEvent { tick: 200, order: 1, bytes: note_bytes(0x80, 60, 0) },
        ];
        let data = smf_with_division(PPQ as u16, write_track(&mut events));
        let parsed = parse_bytes(&data).unwrap();
        let statuses: Vec<u8> = parsed.events.iter().map(|e| e.status).collect();
        let ticks: Vec<i64> = parsed.events.iter().map(|e| e.tick).collect();
        assert_eq!(statuses, vec![0x90, 0x80, 0x90, 0x80]);
        assert_eq!(ticks, vec![0, 100, 100, 200]);
    }

    #[test]
    fn smpte_timestamps_go_through_seconds_and_the_tempo_map() {
        // 25 frames/s, 40 ticks per frame = 1000 ticks per second
        let division = (((-25i16) << 8) | 40) as u16;
        let mut events = vec![
            OutEvent { tick: 0, order: 0, bytes: tempo_meta(120.0) },
            OutEvent { tick: 500, order: 0, bytes: tempo_meta(240.0) },
            OutEvent { tick: 1000, order: 2, bytes: note_bytes(0x90, 60, 100) },
        ];
        let data = smf_with_division(division, write_track(&mut events));
        let parsed = parse_bytes(&data).unwrap();
        // 0.5 s at 120 BPM = 960 ticks, 0.5 s at 240 BPM = 1920 ticks
        assert_eq!(parsed.events[0].tick, 2880);
        assert_eq!(parsed.tempos.iter().map(|t| t.tick).collect::<Vec<_>>(), vec![0, 960]);
    }

    #[test]
    fn save_errors_are_translated_and_name_the_file() {
        let blocking = temp_path("blocking");
        std::fs::write(&blocking, b"x").unwrap();
        let target = blocking.join("child").join("out.mid");
        let song = Song::default();
        let mut pattern = Pattern::default();
        pattern.notes.push(note(0, 96, 0, 60, 0.8, 0));
        let mut song = song;
        song.patterns.push(pattern);
        let err = save_pattern(&song, 0, &target).unwrap_err();
        assert_eq!(err, "Not written: the folder can't be written to. out.mid was not changed.");
        let _ = std::fs::remove_file(&blocking);
    }

    #[test]
    fn writes_and_reads_tempo_meter_and_notes() {
        let mut song = Song::default();
        song.bpm = 100.0;
        song.beats_per_bar = 7;
        song.beat_unit = 8;
        let notes = vec![note(0, 480, 0, 60, 0.8, 2), note(960, 240, 1, 64, 0.5, 4)];
        let bytes = write_notes(&song, &notes, "Track");
        let parsed = parse_bytes(&bytes).unwrap();
        assert_eq!(parsed.bpm, 100.0);
        assert_eq!((parsed.numerator, parsed.denominator), (7, 8));
        assert_eq!(parsed.events.iter().filter(|e| (e.status & 0xF0) == 0x90).count(), 2);
        assert_eq!(parsed.events.iter().filter(|e| (e.status & 0xF0) == 0x80).count(), 2);
        assert_eq!(parsed.track_names, vec![String::new(), "Track".to_string()]);
    }

    #[test]
    fn pattern_round_trips_through_a_file() {
        let mut song = Song::default();
        song.bpm = 123.0;
        song.beats_per_bar = 6;
        song.beat_unit = 8;
        song.channels.push(ChannelDef { name: "Piano".into(), ..Default::default() });
        song.channels.push(ChannelDef { name: "Bass".into(), ..Default::default() });
        let mut pattern = Pattern::default();
        pattern.notes.push(note(0, 480, 0, 60, 0.8, 2));
        pattern.notes.push(note(960, 240, 1, 64, 0.5, 4));
        song.patterns.push(pattern);

        let path = temp_path("round_trip");
        save_pattern(&song, 0, &path).unwrap();
        let loaded = load_song(&path).unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(loaded.bpm, 123.0);
        assert_eq!((loaded.beats_per_bar, loaded.beat_unit), (6, 8));
        assert_eq!(loaded.channels.size(), 2);
        assert_eq!(loaded.patterns[0].notes.size(), 2);
        assert_eq!(loaded.patterns[0].notes[0].key, 60);
        assert_eq!(loaded.patterns[0].notes[0].length, 480);
        assert_eq!(loaded.patterns[0].notes[1].key, 64);
    }

    #[test]
    fn malformed_files_never_panic() {
        let bad: Vec<Vec<u8>> = vec![
            vec![],
            b"MThd".to_vec(),
            b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0".to_vec(), // header, no tracks
            b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0MTrk\xff\xff\xff\xff".to_vec(), // track length past the end
            b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0MTrk\x00\x00\x00\x03\x00\x3c\x64".to_vec(), // data without a status
            b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0MTrk\x00\x00\x00\x04\x00\xff\x51\x03".to_vec(), // truncated meta
            b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0MTrk\x00\x00\x00\x06\xff\xff\xff\xff\xff\xff".to_vec(), // bad VLQ
        ];
        for data in bad {
            let _ = parse_bytes(&data); // must not panic
        }
        assert!(parse_bytes(&[]).is_err());
        assert!(parse_bytes(b"MThd\x00\x00\x00\x06\x00\x00\x00\x01\x01\xe0MTrk\x00\x00\x00\x04\x00\xff\x51\x03").is_err());
    }

    // Rea139Tests.inc: rea139_midi_export_notes_follow_the_playlist
    #[test]
    fn midi_export_notes_follow_the_playlist() {
        let mut song = Song::default();
        song.patterns.resize(2, Pattern::default());
        song.patterns[0].notes = CowVector::from_vec(vec![note(0, 96, 0, 60, 0.8, 0), note(384, 96, 0, 62, 0.8, 0), note(768, 96, 0, 64, 0.8, 0)]);
        song.patterns[1].notes = CowVector::from_vec(vec![note(0, 2000, 0, 48, 0.8, 0)]);
        song.mode = PlayMode::Song;
        song.playlist.clear();
        let a = Clip { pattern: 0, start: 1536, length: 768, ..Default::default() };
        song.playlist.push(a.clone());
        let mut b = a.clone();
        b.start = 4000;
        b.offset = 384;
        b.length = 384;
        song.playlist.push(b);
        let mut c = a.clone();
        c.pattern = 1;
        c.start = 0;
        c.length = 500;
        song.playlist.push(c);
        let mut d = a.clone();
        d.start = 9000;
        d.muted = true;
        song.playlist.push(d);

        let notes = midi_export_notes(&song);
        assert_eq!(notes.len(), 4);
        assert_eq!((notes[0].start, notes[0].key, notes[0].length), (0, 48, 500));
        assert_eq!(notes[1].start, 1536);
        assert_eq!(notes[2].start, 1920);
        assert_eq!((notes[3].start, notes[3].key), (4000, 62));

        song.mode = PlayMode::Pattern;
        song.current_pattern = 0;
        assert_eq!(midi_export_notes(&song).len(), 3);
    }

    // Iss158Tests.inc: iss158_midi_export_writes_what_plays (the pattern clip takeover)
    #[test]
    fn midi_export_writes_what_plays() {
        const BAR: i64 = 4 * PPQ;
        let mut song = Song::default();
        song.bpm = 120.0;
        song.mode = PlayMode::Song;
        song.channels.resize(4, ChannelDef::default());
        song.patterns.resize(4, Pattern::default());
        song.playlist_tracks.resize(4, Default::default());
        song.pattern_clip_takeover = true;
        let make = |p: &mut Pattern, held_channel: i32, held_key: i32, pulse_channel: i32, pulse_key: i32| {
            p.notes.push(Note { start: 0, length: 8 * BAR, channel: held_channel, key: held_key, ..Default::default() });
            for b in 0..32 {
                p.notes.push(Note { start: b * PPQ, length: PPQ / 4, channel: pulse_channel, key: pulse_key, ..Default::default() });
            }
        };
        make(&mut song.patterns[0], 0, 60, 1, 72);
        make(&mut song.patterns[1], 0, 67, 1, 79);
        make(&mut song.patterns[2], 2, 64, 3, 76);
        for b in 0..32 {
            song.patterns[3].notes.push(Note { start: b * PPQ, length: PPQ / 4, channel: 1, key: 72, ..Default::default() });
            if b >= 16 {
                song.patterns[3].notes.push(Note { start: b * PPQ, length: PPQ / 4, channel: 2, key: 76, ..Default::default() });
            }
        }
        for p in &mut song.patterns {
            p.sort_notes();
        }
        let clip = |pattern: i32, start_bar: i64, bars: i64| Clip {
            kind: ClipKind::Pattern,
            pattern,
            start: start_bar * BAR,
            length: bars * BAR,
            ..Default::default()
        };
        song.playlist = CowVector::from_vec(vec![clip(0, 0, 8), clip(0, 2, 2)]);

        let count72 = |notes: &[Note]| notes.iter().filter(|n| n.key == 72).count();
        assert_eq!(count72(&midi_export_notes(&song)), 16);
        song.pattern_clip_takeover = false;
        assert_eq!(count72(&midi_export_notes(&song)), 32 + 8);
    }
}

#[cfg(test)]
mod smf_hardening_tests {
    use super::*;

    fn header(ntrks: u16, division: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&ntrks.to_be_bytes());
        out.extend_from_slice(&division.to_be_bytes());
        out
    }

    fn chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(id);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    fn smf(division: u16, tracks: Vec<Vec<u8>>) -> Vec<u8> {
        let mut out = header(tracks.len() as u16, division);
        for t in tracks {
            out.extend(chunk(b"MTrk", &t));
        }
        out
    }

    #[test]
    fn every_channel_message_parses_after_a_write() {
        let mut events = vec![
            OutEvent { tick: 0, order: 0, bytes: vec![0x90, 60, 100] },
            OutEvent { tick: 10, order: 0, bytes: vec![0xA0, 60, 64] },  // poly pressure
            OutEvent { tick: 20, order: 0, bytes: vec![0xB0, 7, 100] },   // controller
            OutEvent { tick: 30, order: 0, bytes: vec![0xC0, 5] },        // program change
            OutEvent { tick: 40, order: 0, bytes: vec![0xD0, 70] },       // channel pressure
            OutEvent { tick: 50, order: 0, bytes: vec![0xE0, 0, 64] },    // pitch bend
            OutEvent { tick: 60, order: 0, bytes: vec![0xF0, 3, 1, 2, 3] }, // sysex
            OutEvent { tick: 70, order: 0, bytes: vec![0xF7, 2, 0xF8, 0x7F] }, // escape sequence with realtime bytes
            OutEvent { tick: 80, order: 0, bytes: meta(0x06, b"x") },
        ];
        let data = smf(PPQ as u16, vec![write_track(&mut events)]);
        let smf = parse_smf(&data).unwrap();
        let evs = &smf.tracks[0].events;
        assert_eq!(evs.len(), 10); // 6 channel messages, 2 sysex, the marker, the end of track
        assert_eq!((evs[0].status, evs[0].data1, evs[0].data2, evs[0].tick), (0x90, 60, 100, 0));
        assert_eq!((evs[1].status, evs[1].data2), (0xA0, 64));
        assert_eq!((evs[2].status, evs[2].data1, evs[2].data2), (0xB0, 7, 100));
        assert_eq!((evs[3].status, evs[3].data1, evs[3].data2), (0xC0, 5, 0));
        assert_eq!((evs[4].status, evs[4].data1, evs[4].data2), (0xD0, 70, 0));
        assert_eq!((evs[5].status, evs[5].data1, evs[5].data2), (0xE0, 0, 64));
        // the sysex payloads are kept as events and do not desynchronise what follows
        assert_eq!((evs[6].status, evs[6].tick), (0xF0, 60));
        assert_eq!((evs[7].status, evs[7].tick), (0xF7, 70));
        assert_eq!(evs[8].meta, Some(Meta::Marker("x".to_string())));
        assert_eq!(evs[9].status, 0xFF);
    }

    #[test]
    fn running_status_survives_meta_and_sysex() {
        let track = vec![
            0x00, 0x90, 60, 100, // note on
            0x00, 0xFF, 0x06, 0x01, b'x', // marker
            0x00, 62, 100, // running status
            0x00, 0xF0, 0x02, 0x01, 0x02, // sysex
            0x00, 64, 100, // running status again
            0x00, 0xF7, 0x02, 0x03, 0x04, // escape
            0x00, 65, 100, // and again
            0x00, 0xFF, 0x2F, 0x00,
        ];
        let data = smf(PPQ as u16, vec![track]);
        let smf = parse_smf(&data).unwrap();
        let keys: Vec<u8> = smf.tracks[0].events.iter().filter(|e| (e.status & 0xF0) == 0x90).map(|e| e.data1).collect();
        assert_eq!(keys, vec![60, 62, 64, 65]);
        assert!(smf.tracks[0].events.iter().any(|e| e.meta == Some(Meta::Marker("x".to_string()))));
    }

    #[test]
    fn nrpn_rpn_14_bit_and_pitch_bend_round_trip() {
        let mut events = vec![
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 99, 1] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 98, 2] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 6, 64] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 38, 1] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 101, 0] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 100, 0] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 6, 12] },
            OutEvent { tick: 0, order: 0, bytes: vec![0xB0, 38, 34] },
            OutEvent { tick: 10, order: 0, bytes: vec![0xE0, 0, 64] },
            OutEvent { tick: 20, order: 0, bytes: vec![0xC0, 7] },
        ];
        let data = smf(PPQ as u16, vec![write_track(&mut events)]);
        let parsed = parse_bytes(&data).unwrap();
        let ccs: Vec<(u8, u8)> = parsed.events.iter().filter(|e| e.status & 0xF0 == 0xB0).map(|e| (e.data1, e.data2)).collect();
        assert_eq!(ccs, vec![(99, 1), (98, 2), (6, 64), (38, 1), (101, 0), (100, 0), (6, 12), (38, 34)]);
        let bend = parsed.events.iter().find(|e| e.status & 0xF0 == 0xE0).unwrap();
        assert_eq!((bend.tick, bend.data1, bend.data2), (10, 0, 64));
        assert!(parsed.events.iter().any(|e| e.status & 0xF0 == 0xC0 && e.data1 == 7));
    }

    #[test]
    fn tempo_changes_of_every_track_are_in_time_order() {
        let mut a = vec![
            OutEvent { tick: 0, order: 0, bytes: tempo_meta(100.0) },
            OutEvent { tick: 960, order: 0, bytes: tempo_meta(120.0) },
        ];
        let mut b = vec![OutEvent { tick: 0, order: 0, bytes: tempo_meta(150.0) }];
        let data = smf(PPQ as u16, vec![write_track(&mut a), write_track(&mut b)]);
        let parsed = parse_bytes(&data).unwrap();
        assert_eq!(parsed.tempos.iter().map(|t| t.tick).collect::<Vec<_>>(), vec![0, 0, 960]);
        let bpm: Vec<i64> = parsed.tempos.iter().map(|t| tempo_from_value(t.value).round() as i64).collect();
        assert_eq!(bpm, vec![100, 150, 120]);
        assert_eq!(parsed.bpm, 100.0);
    }

    #[test]
    fn zero_length_tracks_unknown_chunks_and_riff_wrapping() {
        // a track with no events
        let parsed = parse_bytes(&smf(PPQ as u16, vec![Vec::new()])).unwrap();
        assert_eq!(parsed.track_names, vec![String::new()]);
        assert!(parsed.events.is_empty());

        // an unknown chunk before the track is skipped
        let mut track = vec![OutEvent { tick: 0, order: 0, bytes: vec![0x90, 60, 100] }];
        let mut data = header(1, PPQ as u16);
        data.extend(chunk(b"XFIH", &[1, 2, 3, 4]));
        data.extend(chunk(b"MTrk", &write_track(&mut track)));
        assert_eq!(parse_bytes(&data).unwrap().events.len(), 1);

        // RIFF / RMID wrapping, with the even-size pad byte
        let midi = smf(PPQ as u16, vec![vec![0x00, 0x90, 60, 100, 0x00, 0xFF, 0x2F, 0x00]]);
        let mut riff = Vec::new();
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&0u32.to_be_bytes());
        riff.extend_from_slice(b"RMID");
        riff.extend_from_slice(b"data");
        riff.extend_from_slice(&midi);
        riff.push(0); // pad
        assert_eq!(parse_bytes(&riff).unwrap().events.len(), 1);

        // trailing garbage, a wrong track count and a RIFF without MThd are refused
        let mut garbage = midi.clone();
        garbage.extend_from_slice(b"junk");
        assert!(parse_bytes(&garbage).is_err());
        let mut wrong_count = header(2, PPQ as u16);
        wrong_count.extend(chunk(b"MTrk", &[]));
        assert!(parse_bytes(&wrong_count).is_err());
        assert!(parse_bytes(b"RIFF\x00\x00\x00\x00RMIDdata").is_err());
    }

    #[test]
    fn smpte_without_tempo_events_uses_seconds() {
        // 30 frames/s, 100 ticks per frame = 3000 ticks per second
        let division = (((-30i16) << 8) | 100) as u16;
        let mut events = vec![OutEvent { tick: 3000, order: 0, bytes: vec![0x90, 60, 100] }];
        let data = smf(division, vec![write_track(&mut events)]);
        let parsed = parse_bytes(&data).unwrap();
        assert_eq!(parsed.events[0].tick, 2 * PPQ); // one second at 120 BPM
    }

    #[test]
    fn malformed_tracks_never_panic() {
        let bad: Vec<Vec<u8>> = vec![
            smf(PPQ as u16, vec![vec![0x00, 0xF0, 0x05, 0x01]]), // sysex length past the track
            smf(PPQ as u16, vec![vec![0x00, 0x3C, 0x64]]),       // data without a status
            smf(0x8000, vec![Vec::new()]),                       // SMPTE with no ticks per frame
            smf(PPQ as u16, vec![vec![0x00, 0xFF, 0x51, 0x7F]]), // meta length past the track
            smf(PPQ as u16, vec![vec![0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]]), // VLQ overflow
            {
                let mut d = header(1, PPQ as u16);
                d.extend_from_slice(b"MTrk");
                d.extend_from_slice(&u32::MAX.to_be_bytes());
                d
            },
        ];
        for data in bad {
            assert!(parse_bytes(&data).is_err());
        }
    }
}

#[cfg(test)]
mod export_stability_tests {
    use super::*;
    use crate::keyregions::{add_key_marker, fl_scale_named, major_scale, Key, State, StateKind};
    use lynx_core::song::automation::PatternEvent;

    #[test]
    fn song_export_import_export_is_byte_stable() {
        let mut song = Song::default();
        song.bpm = 120.0;
        song.channels.push(ChannelDef { name: "Piano".into(), ..Default::default() });
        song.channels.push(ChannelDef { name: "Bass".into(), ..Default::default() });
        song.channels.push(ChannelDef { name: "Lead".into(), ..Default::default() });

        let mut pattern = Pattern::default();
        pattern.notes.push(Note { start: 0, length: 480, channel: 0, key: 60, velocity: 0.8, colour: 0, ..Default::default() });
        pattern.notes.push(Note { start: 480, length: 240, channel: 2, key: 72, velocity: 0.6, colour: 2, ..Default::default() });
        pattern.notes.push(Note { start: 960, length: 240, channel: 1, key: 45, velocity: 0.5, colour: 1, ..Default::default() });
        let tempos = vec![
            PatternEvent { tick: 0, value: value_from_tempo(120.0) },
            PatternEvent { tick: 960, value: value_from_tempo(140.0) },
            PatternEvent { tick: 1920, value: value_from_tempo(90.0) },
        ];
        crate::midi_import::set_tempo_events(&mut pattern, &tempos, 0);
        add_key_marker(&mut pattern, 0, State { kind: StateKind::Key, value: Key { root: 0, fl_scale: major_scale() } });
        add_key_marker(&mut pattern, 1920, State { kind: StateKind::Key, value: Key { root: 2, fl_scale: fl_scale_named("Other Dorian") } });
        song.patterns.push(pattern);
        song.current_pattern = 0;

        let dir = std::env::temp_dir();
        let a = dir.join(format!("lynx_midi_stable_a_{}.mid", std::process::id()));
        let b = dir.join(format!("lynx_midi_stable_b_{}.mid", std::process::id()));
        save_song(&song, &a).unwrap();
        let loaded = load_song(&a).unwrap();
        save_song(&loaded, &b).unwrap();
        let first = std::fs::read(&a).unwrap();
        let second = std::fs::read(&b).unwrap();
        let _ = std::fs::remove_file(&a);
        let _ = std::fs::remove_file(&b);
        assert_eq!(first, second);
    }
}

#[cfg(test)]
mod smf_fuzz_tests {
    use super::*;

    // deterministic xorshift
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn range(&mut self, n: u32) -> u32 {
            if n == 0 { 0 } else { (self.next() % n as u64) as u32 }
        }
    }

    fn header(ntrks: u16, division: u16) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"MThd");
        out.extend_from_slice(&6u32.to_be_bytes());
        out.extend_from_slice(&1u16.to_be_bytes());
        out.extend_from_slice(&ntrks.to_be_bytes());
        out.extend_from_slice(&division.to_be_bytes());
        out
    }

    fn chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(id);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    fn base_file() -> Vec<u8> {
        let mut a = vec![
            OutEvent { tick: 0, order: 0, bytes: tempo_meta(120.0) },
            OutEvent { tick: 0, order: 0, bytes: meta(0x58, &[4, 2, 1, 96]) },
            OutEvent { tick: 0, order: 0, bytes: meta(0x59, &[0, 0]) },
            OutEvent { tick: 0, order: 0, bytes: vec![0x90, 60, 100] },
            OutEvent { tick: 240, order: 1, bytes: vec![0x80, 60, 0] },
            OutEvent { tick: 480, order: 0, bytes: vec![0xB0, 7, 90] },
            OutEvent { tick: 480, order: 0, bytes: vec![0xE0, 0, 64] },
            OutEvent { tick: 720, order: 0, bytes: vec![0xF0, 3, 1, 2, 3] },
            OutEvent { tick: 720, order: 0, bytes: vec![0xF7, 2, 0xF8, 0x7F] },
        ];
        let mut b = vec![
            OutEvent { tick: 0, order: 0, bytes: vec![0x91, 64, 80] },
            OutEvent { tick: 960, order: 1, bytes: vec![0x81, 64, 0] },
            OutEvent { tick: 960, order: 0, bytes: tempo_meta(140.0) },
        ];
        let mut out = header(2, PPQ as u16);
        out.extend(chunk(b"MTrk", &write_track(&mut a)));
        out.extend(chunk(b"MTrk", &write_track(&mut b)));
        out
    }

    #[test]
    fn parser_survives_truncations_and_byte_flips() {
        let base = base_file();
        assert!(parse_bytes(&base).is_ok());
        let mut rng = Rng(0x0123_4567_89AB_CDEF);
        let mut panics = 0;
        for _ in 0..3000 {
            let mut data = base.clone();
            match rng.range(3) {
                0 => {
                    let cut = rng.range(data.len() as u32 + 1) as usize;
                    data.truncate(cut);
                }
                1 => {
                    let flips = 1 + rng.range(8);
                    for _ in 0..flips {
                        if data.is_empty() {
                            break;
                        }
                        let i = rng.range(data.len() as u32) as usize;
                        data[i] ^= 1 << rng.range(8);
                    }
                }
                _ => {
                    let extra = rng.range(16);
                    for _ in 0..extra {
                        data.push(rng.next() as u8);
                    }
                }
            }
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = parse_bytes(&data);
                let _ = parse_notes(&data);
            }));
            if outcome.is_err() {
                panics += 1;
            }
        }
        assert_eq!(panics, 0);
    }

    #[test]
    fn generated_messages_round_trip() {
        let mut rng = Rng(0xDEAD_BEEF_1234_5678);
        for _ in 0..500 {
            let mut events: Vec<OutEvent> = Vec::new();
            let mut expected: Vec<(i64, u8, u8, u8)> = Vec::new();
            let mut tick = 0i64;
            for _ in 0..rng.range(50) {
                tick += rng.range(50) as i64;
                let ch = rng.range(16) as u8;
                let kind = rng.range(10);
                let (bytes, tuple) = match kind {
                    0 => {
                        let key = rng.range(128) as u8;
                        let vel = 1 + rng.range(127) as u8;
                        (vec![0x90 | ch, key, vel], (tick, 0x90 | ch, key, vel))
                    }
                    1 => {
                        let key = rng.range(128) as u8;
                        (vec![0x80 | ch, key, 0], (tick, 0x80 | ch, key, 0))
                    }
                    2 => {
                        let key = rng.range(128) as u8;
                        let v = rng.range(128) as u8;
                        (vec![0xA0 | ch, key, v], (tick, 0xA0 | ch, key, v))
                    }
                    3 => {
                        let cc = rng.range(128) as u8;
                        let v = rng.range(128) as u8;
                        (vec![0xB0 | ch, cc, v], (tick, 0xB0 | ch, cc, v))
                    }
                    4 => {
                        let v = rng.range(128) as u8;
                        (vec![0xC0 | ch, v], (tick, 0xC0 | ch, v, 0))
                    }
                    5 => {
                        let v = rng.range(128) as u8;
                        (vec![0xD0 | ch, v], (tick, 0xD0 | ch, v, 0))
                    }
                    6 => {
                        let lsb = rng.range(128) as u8;
                        let msb = rng.range(128) as u8;
                        (vec![0xE0 | ch, lsb, msb], (tick, 0xE0 | ch, lsb, msb))
                    }
                    7 => {
                        let len = 1 + rng.range(8) as usize;
                        let mut bytes = vec![0xF0, len as u8];
                        for _ in 0..len {
                            bytes.push(rng.next() as u8);
                        }
                        (bytes, (tick, 0xF0, 0, 0))
                    }
                    8 => {
                        let len = 1 + rng.range(8) as usize;
                        let mut bytes = vec![0xF7, len as u8];
                        for _ in 0..len {
                            bytes.push(rng.next() as u8);
                        }
                        (bytes, (tick, 0xF7, 0, 0))
                    }
                    _ => {
                        let kind = rng.range(5);
                        let payload: Vec<u8> = match kind {
                            0 => vec![(rng.range(128)) as u8, (rng.range(128)) as u8, (rng.range(128)) as u8], // tempo
                            1 => vec![4, 2, 1, 96],
                            2 => vec![(rng.range(8)) as u8, (rng.range(2)) as u8],
                            3 => b"marker".to_vec(),
                            _ => b"name".to_vec(),
                        };
                        let meta_kind = [0x51u8, 0x58, 0x59, 0x06, 0x03][kind as usize];
                        (meta(meta_kind, &payload), (tick, 0xFF, meta_kind, 0))
                    }
                };
                events.push(OutEvent { tick, order: 0, bytes });
                expected.push(tuple);
            }
            let track = write_track(&mut events);
            let parsed = parse_track(&track).unwrap();
            let got: Vec<(i64, u8, u8, u8)> = parsed
                .iter()
                .filter(|e| !(e.status == 0xFF && e.data1 == 0x2F))
                .map(|e| (e.tick, e.status, e.data1, e.data2))
                .collect();
            expected.sort_by_key(|e| e.0); // stable, as write_track's sort
            assert_eq!(got, expected);
            let file = header(1, PPQ as u16).into_iter().chain(chunk(b"MTrk", &track)).collect::<Vec<_>>();
            assert!(parse_smf(&file).is_some());
        }
    }

    #[test]
    fn generated_multi_track_files_round_trip() {
        let mut rng = Rng(0x5EED_1234_ABCD_0001);
        for _ in 0..100 {
            let track_count = 1 + rng.range(4) as usize;
            let mut tracks: Vec<Vec<u8>> = Vec::new();
            let mut expected: Vec<Vec<(i64, u8, u8, u8)>> = Vec::new();
            for _ in 0..track_count {
                let mut events = Vec::new();
                let mut want = Vec::new();
                let mut tick = 0i64;
                for _ in 0..rng.range(30) {
                    tick += rng.range(20) as i64;
                    let ch = rng.range(16) as u8;
                    let (bytes, tuple) = match rng.range(6) {
                        0 => {
                            let key = rng.range(128) as u8;
                            let vel = 1 + rng.range(127) as u8;
                            (vec![0x90 | ch, key, vel], (tick, 0x90 | ch, key, vel))
                        }
                        1 => {
                            let key = rng.range(128) as u8;
                            (vec![0x80 | ch, key, 0], (tick, 0x80 | ch, key, 0))
                        }
                        2 => {
                            let cc = rng.range(128) as u8;
                            let v = rng.range(128) as u8;
                            (vec![0xB0 | ch, cc, v], (tick, 0xB0 | ch, cc, v))
                        }
                        3 => {
                            let lsb = rng.range(128) as u8;
                            let msb = rng.range(128) as u8;
                            (vec![0xE0 | ch, lsb, msb], (tick, 0xE0 | ch, lsb, msb))
                        }
                        4 => {
                            let len = rng.range(6) as usize;
                            let mut bytes = vec![0xF0, len as u8];
                            for _ in 0..len {
                                bytes.push(rng.next() as u8);
                            }
                            (bytes, (tick, 0xF0, 0, 0))
                        }
                        _ => {
                            let payload = [rng.range(128) as u8; 3];
                            (meta(0x51, &payload), (tick, 0xFF, 0x51, 0))
                        }
                    };
                    events.push(OutEvent { tick, order: 0, bytes });
                    want.push(tuple);
                }
                want.sort_by_key(|e| e.0);
                tracks.push(write_track(&mut events));
                expected.push(want);
            }
            let file = header(track_count as u16, PPQ as u16).into_iter().chain(
                tracks.iter().flat_map(|t| chunk(b"MTrk", t)),
            ).collect::<Vec<_>>();
            let parsed = parse_smf(&file).unwrap();
            assert_eq!(parsed.tracks.len(), track_count);
            for (t, want) in expected.iter().enumerate() {
                let got: Vec<(i64, u8, u8, u8)> = parsed.tracks[t]
                    .events
                    .iter()
                    .filter(|e| !(e.status == 0xFF && e.data1 == 0x2F))
                    .map(|e| (e.tick, e.status, e.data1, e.data2))
                    .collect();
                assert_eq!(&got, want);
            }
        }
    }
}
