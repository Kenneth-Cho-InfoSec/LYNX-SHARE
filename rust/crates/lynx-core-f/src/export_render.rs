//! The engine-facing half of `src/core/ExportOptions.cpp`: the song that is rendered, the
//! inserts and channels that become stems, marker sections, MIDI export notes and FL's extra
//! data in WAV files. The renderer itself lives in `lynx-engine`; this module is its plan.

use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom, Write};

use lynx_core::song::automation::{AutomationTarget, AutomationTargetKind};
use lynx_core::song::clip::{stretched_clips_loop, split_clip, Clip, ClipKind};
use lynx_core::song::marker::Marker;
use lynx_core::song::markerplan::{make_marker_plan, markers, JumpKind};
use lynx_core::song::meter::meter_unit;
use lynx_core::song::mixer::{EffectKind, EffectSlot};
use lynx_core::song::note::Note;
use lynx_core::song::patternblocks;
use lynx_core::song::pdc::compute_pdc;
use lynx_core::song::project::PlayMode;
use lynx_core::song::scheduler::pattern_clip_stops_at;
use lynx_core::song::session_ids::refs::targets_insert;
use lynx_core::song::song::{fruity_sends_of, slot_connections, Song};
use lynx_core::song::values::MAX_SLOT_SENDS;

use crate::export_options::{formats_of, Options, Range, Stems};

/// The selection exists (loop region set and inside the song).
pub fn has_selection(song: &Song) -> bool {
    song.loop_end > song.loop_start && song.loop_start >= 0
}

/// The spans of the song an export plays, in order.
pub fn export_spans(song: &Song) -> Vec<(i64, i64)> {
    let mut spans = export_spans_fl_actions(song);
    let from = markers::range_marker_start(song);
    let to_marker = markers::range_marker_end(song);
    if from < 0 && to_marker < 0 {
        return spans;
    }
    let start = from.max(0);
    let stop = if to_marker > start { to_marker } else { song.song_length().max(start) };
    if stop > song.song_length() && !spans.is_empty() {
        let last = spans.last_mut().unwrap();
        last.1 = last.1.max(stop);
    }
    let cut: Vec<(i64, i64)> = spans
        .iter()
        .filter(|p| p.1.min(stop) > p.0.max(start))
        .map(|p| (p.0.max(start), p.1.min(stop)))
        .collect();
    if cut.is_empty() { vec![(start, start)] } else { cut }
}

/// FL's marker actions alone, before `export_spans` cuts them to LYNX's `=START` / `=END`.
pub fn export_spans_fl_actions(song: &Song) -> Vec<(i64, i64)> {
    let end = song.song_length();
    if !song.export_markers || end <= 0 {
        return vec![(0, end.max(0))];
    }
    let plan = make_marker_plan(song, false);
    let mut spans = Vec::new();
    let mut pos = plan.start.clamp(0, end);
    let mut jumped = false;
    for _guard in 0..=lynx_core::song::markerplan::MAX_JUMPS {
        if pos >= end {
            break;
        }
        let mut next: Option<&lynx_core::song::markerplan::MarkerJump> = None;
        for j in plan.jumps.iter().take(plan.count) {
            if (j.at > pos || (jumped && j.at == pos)) && j.at < end && j.kind != JumpKind::Pause && j.to > j.at {
                next = Some(j);
                break;
            }
        }
        let Some(next) = next else { break };
        if next.at > pos {
            spans.push((pos, next.at));
        }
        pos = next.to;
        jumped = true;
    }
    if pos < end {
        spans.push((pos, end));
    }
    if spans.is_empty() {
        spans.push((0, 0));
    }
    spans
}

/// The song copy a render plays: the range (repeated), with a tail.
pub fn make_render_song(song: &Song, o: &Options, tail_ticks: i64) -> (Song, i64, i64) {
    let expanded = if patternblocks::active(song) {
        let mut s = song.clone();
        patternblocks::expand_song(&mut s);
        Some(s)
    } else {
        None
    };
    let song = expanded.as_ref().unwrap_or(song);
    let mut base = song.clone();
    base.audition_lane = -1;
    base.audition_comp = -1;
    let mut length;

    let spans = if o.range == Range::Song { export_spans(song) } else { Vec::new() };
    let range_markers = o.range == Range::Song
        && (markers::range_marker_start(song) >= 0 || markers::range_marker_end(song) >= 0);
    let follows_markers =
        spans.len() > 1 || spans.first().is_some_and(|s| s.0 > 0) || range_markers;
    if (o.range == Range::Selection && has_selection(song)) || follows_markers {
        let pieces = if follows_markers { spans } else { vec![(song.loop_start, song.loop_end)] };
        let mut cropped: Vec<Clip> = Vec::new();
        let mut ordered: Vec<Clip> = song.playlist.iter().cloned().collect();
        ordered.sort_by_key(|c| c.start); // stable: the list's order for equal starts
        let mut at = 0i64;
        for (from, to) in pieces {
            for mut clip in ordered.iter().cloned() {
                if clip.end() <= from || clip.start >= to || clip.length <= 0 {
                    continue;
                }
                if clip.start < from {
                    clip = split_clip(&mut clip, from, 0);
                }
                if clip.end() > to {
                    let _ = split_clip(&mut clip, to, 0); // keeps the head
                }
                clip.start += at - from;
                cropped.push(clip);
            }
            at += to - from;
        }
        base.playlist = cropped.into();
        base.mode = PlayMode::Song;
        let (b, _ignored) = Song::make_export_song(&base, true, 0);
        base = b;
        length = at;

        if base.playlist.is_empty() {
            let mut silence = lynx_core::song::pattern::Pattern::default();
            silence.name = "(silence)".into();
            base.patterns.push(silence);
            let mut silent = Clip::default();
            silent.pattern = base.patterns.len() as i32 - 1;
            silent.length = length;
            base.playlist.push(silent);
        }
    } else {
        let whole = o.range == Range::Song || o.range == Range::Selection;
        let (b, len) = Song::make_export_song(song, whole, 0);
        base = b;
        length = len;
    }
    base.audition_lane = -1;
    base.audition_comp = -1;

    length = length.max(1);
    let loop_ticks = length;

    let loops = o.loops.clamp(1, 16);
    if loops > 1 {
        let once: Vec<Clip> = base.playlist.iter().cloned().collect();
        for k in 1..loops {
            for mut clip in once.iter().cloned() {
                clip.start += length * k as i64;
                base.playlist.push(clip);
            }
        }
    }
    let music_ticks = length * loops as i64;

    if tail_ticks > 0 {
        let mut tail_pattern = lynx_core::song::pattern::Pattern::default();
        tail_pattern.name = "(tail)".into();
        base.patterns.push(tail_pattern);
        let mut tail = Clip::default();
        tail.pattern = base.patterns.len() as i32 - 1;
        tail.start = music_ticks;
        tail.length = tail_ticks + base.bar_ticks();
        base.playlist.push(tail);
    }

    if !o.master_effects && !base.mixer.is_empty() {
        base.mixer.edit()[0].effects.clear();
    }
    if !o.insert_effects {
        for t in 1..base.mixer.size() {
            base.mixer.edit()[t].effects.clear();
        }
    }
    if o.disable_max_polyphony {
        for c in base.channels.edit() {
            c.max_polyphony = 0;
        }
    }
    for a in &mut base.arrangements {
        for m in &mut a.markers {
            if matches!(m.action, Marker::MARKER_LOOP | Marker::MARKER_SKIP | Marker::MARKER_PAUSE | Marker::SONG_LOOP | Marker::START) {
                m.action = Marker::NONE;
            }
        }
    }
    base.mode = PlayMode::Song;
    base.loop_start = 0;
    base.loop_end = 0;
    (base, music_ticks, loop_ticks)
}

/// Inserts that get sound (Master excluded).
pub fn stem_tracks(song: &Song) -> Vec<i32> {
    let n = song.mixer.size() as i32;
    let mut fed: BTreeSet<i32> = BTreeSet::new();
    for c in song.channels.iter() {
        if c.instrument == lynx_core::song::channel::InstrumentKind::Plugin {
            for route in &c.plugin.outputs {
                if route.offset != 0 && (route.active != 0 || c.plugin.process_inactive) {
                    fed.insert(c.mixer_track + route.offset);
                }
            }
        }
        if c.instrument == lynx_core::song::channel::InstrumentKind::Fpc {
            if let Some(kit) = lynx_core_d::fpc::read(c.plugin_state.as_slice()) {
                for pad in &kit.pads {
                    if pad.output != 0 {
                        fed.insert(c.mixer_track + pad.output);
                    }
                }
            }
        }
        if c.instrument == lynx_core::song::channel::InstrumentKind::Patcher {
            for (k, t) in c.patcher.output_tracks.iter().enumerate() {
                fed.insert(if *t >= 0 { *t } else { c.mixer_track + k as i32 + 1 });
            }
        }
    }
    for src in 1..n {
        for tap in fruity_sends_of(song, src) {
            fed.insert(tap.target);
        }
    }
    let mut out = Vec::new();
    for t in 1..n {
        let mut used = fed.contains(&t) || song.channels.iter().any(|c| c.mixer_track == t);
        for src in 1..n {
            if used {
                break;
            }
            used = src != t && song.routes(src, t);
        }
        if used {
            out.push(t);
        }
    }
    out
}

/// The inserts of `only` (each once, in mixer order, Master excluded); empty = `stem_tracks`.
pub fn stem_tracks_only(song: &Song, only: &[i32]) -> Vec<i32> {
    if only.is_empty() {
        return stem_tracks(song);
    }
    let mut out: Vec<i32> = only.iter().copied().filter(|t| *t > 0 && *t < song.mixer.size() as i32).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Channels that play something in the range.
pub fn stem_channels(original: &Song, range: Range) -> Vec<i32> {
    let expanded = if patternblocks::active(original) {
        let mut s = original.clone();
        patternblocks::expand_song(&mut s);
        Some(s)
    } else {
        None
    };
    let song = expanded.as_ref().unwrap_or(original);
    let mut used: BTreeSet<i32> = BTreeSet::new();
    fn add_pattern(used: &mut BTreeSet<i32>, song: &Song, p: i32) {
        if p < 0 || p as usize >= song.patterns.len() {
            return;
        }
        for n in song.patterns[p as usize].notes.iter() {
            used.insert(n.channel);
        }
    }
    if range == Range::Pattern || song.playlist.is_empty() {
        add_pattern(&mut used, song, song.current_pattern);
    } else {
        for c in song.playlist.iter() {
            if c.muted || song.is_track_muted(c.track) {
                continue;
            }
            if c.kind == ClipKind::Pattern {
                add_pattern(&mut used, song, c.pattern);
            } else if c.kind == ClipKind::Audio {
                used.insert(c.channel);
            }
        }
    }
    used.into_iter()
        .filter(|c| *c >= 0 && (*c as usize) < song.channels.size() && !song.channels[*c as usize].muted)
        .collect()
}

/// Only `channel` plays; `dry` removes its insert's sends and routes it to the Master.
pub fn make_channel_stem_song(song: &Song, channel: i32, dry: bool) -> Song {
    let mut out = song.clone();
    for c in 0..out.channels.size() {
        if c as i32 != channel {
            out.channels.edit()[c].muted = true;
        }
    }
    if dry && channel >= 0 && (channel as usize) < out.channels.size() {
        let t = out.channels[channel as usize].mixer_track;
        if t > 0 && (t as usize) < out.mixer.size() {
            let track = &mut out.mixer.edit()[t as usize];
            track.sends.clear();
            if !track.to_master {
                track.to_master = true;
                track.master_level = 1.0;
            }
        }
    }
    out
}

/// The notes FL's "MIDI file..." export writes.
pub fn midi_export_notes(original: &Song) -> Vec<Note> {
    let expanded = if patternblocks::active(original) {
        let mut s = original.clone();
        patternblocks::expand_song(&mut s);
        Some(s)
    } else {
        None
    };
    let song = expanded.as_ref().unwrap_or(original);
    let mut out: Vec<Note> = Vec::new();
    let track_muted = |track: i32| {
        track >= 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].muted
    };
    if song.mode == PlayMode::Song {
        for (clip_index, c) in song.playlist.iter().enumerate() {
            if c.kind != ClipKind::Pattern || c.muted || c.length <= 0 || track_muted(c.track) || c.pattern < 0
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
    let no_pattern_clip = song.playlist.iter().all(|c| c.kind != ClipKind::Pattern);
    if out.is_empty() && (song.mode != PlayMode::Song || no_pattern_clip) {
        if song.current_pattern >= 0 && (song.current_pattern as usize) < song.patterns.len() {
            for n in song.patterns[song.current_pattern as usize].notes.iter() {
                if !n.muted {
                    out.push(n.clone());
                }
            }
        }
    }
    out.sort_by_key(|n| n.start); // stable
    out
}

/// A stretch of the song between two Playlist markers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub start: i64,
    pub end: i64,
}

/// The song's sections: the plain Playlist markers.
pub fn marker_sections(song: &Song) -> Vec<Section> {
    let mut out = Vec::new();
    let end = song.song_length();
    if end <= 0 {
        return out;
    }
    let mut cuts: Vec<(i64, String)> = Vec::new();
    for (index, m) in song.markers_ref().iter().enumerate() {
        if m.action != Marker::NONE || m.is_signature() || m.tick < 0 || m.tick >= end {
            continue;
        }
        cuts.push((m.tick, if m.name.is_empty() { format!("Marker {}", index + 1) } else { m.name.clone() }));
    }
    cuts.sort_by_key(|c| c.0); // stable
    cuts.dedup_by_key(|c| c.0);
    if cuts.is_empty() {
        return out;
    }
    if cuts[0].0 > 0 {
        out.push(Section { name: "Start".into(), start: 0, end: cuts[0].0 });
    }
    for (i, (tick, name)) in cuts.iter().enumerate() {
        out.push(Section { name: name.clone(), start: *tick, end: cuts.get(i + 1).map(|c| c.0).unwrap_or(end) });
    }
    out
}

pub fn make_section_song(song: &Song, section: &Section) -> Song {
    let mut copy = song.clone();
    copy.loop_start = section.start;
    copy.loop_end = section.end;
    copy
}

pub fn section_options(mut o: Options) -> Options {
    o.range = Range::Selection;
    o.loops = 1;
    o.sections = false;
    o.song_sections = false;
    o
}

pub fn exports_sections(song: &Song, o: &Options) -> bool {
    (o.sections || o.song_sections) && o.range == Range::Song && !o.master && !export_sections(song, o).is_empty()
}

/// The Sections lane's sections, in song order.
pub fn lane_sections(song: &Song) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for s in song.sections_ref() {
        if s.length > 0 {
            let index = out.len() + 1;
            out.push(Section {
                name: if s.name.is_empty() { format!("Section {index}") } else { s.name.clone() },
                start: s.start,
                end: s.end(),
            });
        }
    }
    out
}

pub fn export_sections(song: &Song, o: &Options) -> Vec<Section> {
    if o.song_sections {
        lane_sections(song)
    } else if o.sections {
        marker_sections(song)
    } else {
        Vec::new()
    }
}

/// "<base> - <NN> <name>" (no extension).
pub fn section_base_name(base: &str, number: i32, count: i32, name: &str) -> String {
    let digits = if count >= 100 { format!("{number:03}") } else { format!("{number:02}") };
    let clean = legal_name(name);
    format!("{base} - {digits}{}", if clean.is_empty() { String::new() } else { format!(" {clean}") })
}

fn legal_name(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .map(|ch| if "<>:\"/\\|?*".contains(ch) || (ch as u32) < 32 { '_' } else { ch })
        .collect();
    while clean.ends_with(' ') || clean.ends_with('.') {
        clean.pop();
    }
    let first = clean.find(|c: char| c != ' ');
    match first {
        Some(i) => clean[i..].to_string(),
        None => String::new(),
    }
}

// MixerOps::currentTrack: the LAST insert (t > 0) marked current, scanning from the end,
// or -1 when there is none (the Master alone does not count).
fn current_track(song: &Song) -> i32 {
    for t in (1..song.mixer.size() as i32).rev() {
        if song.mixer[t as usize].current {
            return t;
        }
    }
    -1
}

pub fn includes_current_stem(song: &Song, o: &Options) -> bool {
    o.stems_include_current && o.stems == Stems::MixerTracks && current_track(song) > 0
}

/// The Current track's source alone with the Current track's effects after it.
pub fn current_stem_song(song: &Song, source: i32) -> Song {
    let c = current_track(song);
    let mut out = song.clone();
    if c <= 0 {
        return out;
    }
    let src = if source <= 0 || source == c || source >= song.mixer.size() as i32 { 0 } else { source };
    let effects: Vec<_> = song.mixer[c as usize].effects.iter().cloned().collect();
    {
        let chain = &mut out.mixer.edit()[src as usize].effects;
        for fx in effects {
            if chain.size() < lynx_core::song::mixer::MAX_EFFECT_SLOTS {
                chain.push(fx);
            }
        }
    }
    out.mixer.edit()[c as usize].effects.clear();
    if src > 0 { Song::make_bounce_song(&out, src) } else { out }
}

/// How many files an export writes.
pub fn file_count(song: &Song, o: &Options, only_tracks: &[i32]) -> i32 {
    let per_render = formats_of(o).len() as i32;
    let parts = |s: &Song, with: &Options| -> i32 {
        if with.stems == Stems::None {
            return 1;
        }
        let stems = if with.stems == Stems::MixerTracks {
            stem_tracks_only(s, only_tracks).len() as i32
        } else {
            stem_channels(s, with.range).len() as i32
        };
        stems + if with.stems_include_master { 1 } else { 0 } + if includes_current_stem(s, with) { 1 } else { 0 }
    };
    if !exports_sections(song, o) {
        return parts(song, o) * per_render;
    }
    let mut files = 0;
    for section in export_sections(song, o) {
        files += parts(&make_section_song(song, &section), &section_options(o.clone()));
    }
    files * per_render
}

/// FL's extra data in an exported WAV file.
#[derive(Clone, Debug, PartialEq)]
pub struct WavExtras {
    pub loop_: bool,
    pub music_frames: i64,
    pub acid: bool,
    pub tempo: f32,
    pub numerator: i32,
    pub denominator: i32,
    pub markers: Vec<Cue>,
}

// ExportOptions.h WavExtras defaults: tempo 120, numerator/denominator 4/4.
impl Default for WavExtras {
    fn default() -> Self {
        Self {
            loop_: false,
            music_frames: 0,
            acid: false,
            tempo: 120.0,
            numerator: 4,
            denominator: 4,
            markers: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cue {
    pub frame: i64,
    pub name: String,
}

pub fn wav_extras(song: &Song, o: &Options, sample_rate: f64) -> WavExtras {
    let mut x = WavExtras::default();
    let (copy, music_ticks, loop_ticks) = make_render_song(song, o, 0);
    x.music_frames = (copy.seconds_for_ticks(music_ticks) * sample_rate).round() as i64;
    x.loop_ = o.loop_markers;
    x.acid = o.save_tempo;
    x.tempo = song.bpm as f32;
    x.numerator = song.beats_per_bar.max(1);
    x.denominator = meter_unit(song.beat_unit);
    if o.playlist_markers {
        let selection = o.range == Range::Selection && has_selection(song);
        let start = if selection { song.loop_start } else { 0 };
        let end = if selection { song.loop_end } else { start + loop_ticks };
        let start_seconds = song.seconds_for_ticks(start);
        for m in song.markers_ref() {
            if m.action == Marker::NONE && !m.is_signature() && m.tick >= start && m.tick < end {
                x.markers.push(Cue {
                    frame: ((song.seconds_for_ticks(m.tick) - start_seconds) * sample_rate).round() as i64,
                    name: m.name.clone(),
                });
            }
        }
        x.markers.sort_by_key(|m| m.frame); // stable
    }
    x
}

fn put32(b: &mut Vec<u8>, v: u32) {
    for i in 0..4 {
        b.push((v >> (8 * i)) as u8);
    }
}
fn put16(b: &mut Vec<u8>, v: u16) {
    for i in 0..2 {
        b.push((v >> (8 * i)) as u8);
    }
}
fn put_tag(b: &mut Vec<u8>, tag: &[u8; 4]) {
    b.extend_from_slice(tag);
}
fn put_float(b: &mut Vec<u8>, f: f32) {
    put32(b, f.to_bits());
}
fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], body: &[u8]) {
    put_tag(out, tag);
    put32(out, body.len() as u32);
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

pub fn wav_extra_chunks(x: &WavExtras, sample_rate: f64, data_frames: i64) -> Vec<u8> {
    let mut out = Vec::new();
    if x.loop_ {
        let mut b = Vec::new();
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, (1.0e9 / sample_rate.max(1.0)).round() as u32);
        put32(&mut b, 60);
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, 0);
        put32(&mut b, 1);
        put32(&mut b, 0);
        put32(&mut b, 0x20000);
        put32(&mut b, 0x400);
        put32(&mut b, 0);
        put32(&mut b, (x.music_frames - 1).max(0) as u32);
        put32(&mut b, 0);
        put32(&mut b, 0);
        chunk(&mut out, b"smpl", &b);
    }
    if x.acid {
        let mut b = Vec::new();
        put32(&mut b, 4);
        put16(&mut b, 60);
        put16(&mut b, 0x80);
        put_float(&mut b, 0.0);
        put32(&mut b, (data_frames as f64 * x.tempo as f64 / (sample_rate.max(1.0) * 60.0)).round() as u32);
        put16(&mut b, x.numerator as u16);
        put16(&mut b, x.denominator as u16);
        put_float(&mut b, x.tempo);
        chunk(&mut out, b"acid", &b);
    }
    if !x.markers.is_empty() {
        let mut cue = Vec::new();
        let mut adtl = Vec::new();
        let mut tlst = Vec::new();
        put32(&mut cue, x.markers.len() as u32);
        put_tag(&mut adtl, b"adtl");
        for (i, m) in x.markers.iter().enumerate() {
            let id = 0x10000 + i as u32;
            let frame = m.frame.max(0) as u32;
            put32(&mut cue, id);
            put32(&mut cue, frame);
            put_tag(&mut cue, b"data");
            put32(&mut cue, 0);
            put32(&mut cue, 0);
            put32(&mut cue, frame);
            let name = if m.name.is_empty() { format!("Marker {i}") } else { m.name.clone() };
            let mut l = Vec::new();
            put32(&mut l, id);
            l.extend_from_slice(name.as_bytes());
            l.push(0);
            chunk(&mut adtl, b"labl", &l);
        }
        chunk(&mut out, b"cue ", &cue);
        chunk(&mut out, b"LIST", &adtl);
        if x.markers.len() < 0x7e {
            put32(&mut tlst, x.markers.len() as u32);
            for i in 0..x.markers.len() {
                put_tag(&mut tlst, b"cue ");
                put32(&mut tlst, 0x10000 + i as u32 - 1);
                put32(&mut tlst, 1);
                tlst.push(0xff);
                tlst.push(((0x3c + i).min(0x83)) as u8);
                tlst.push(0x90);
                tlst.push(0);
                put32(&mut tlst, 0);
                put32(&mut tlst, 0);
            }
            chunk(&mut out, b"tlst", &tlst);
        }
    }
    out
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Appends `chunks` to a RIFF/WAVE file and fixes the RIFF size.
pub fn append_wav_chunks(path: &str, chunks: &[u8]) -> bool {
    if chunks.is_empty() {
        return true;
    }
    let Ok(mut f) = std::fs::OpenOptions::new().read(true).write(true).open(path) else {
        return false;
    };
    let mut head = [0u8; 12];
    if f.read_exact(&mut head).is_err() || &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return false;
    }
    let Ok(size) = f.seek(SeekFrom::End(0)) else { return false };
    let mut tail: Vec<u8> = Vec::new();
    if size % 2 != 0 {
        tail.push(0);
    }
    tail.extend_from_slice(chunks);
    if size + tail.len() as u64 - 8 > 0xffff_ffff {
        return false;
    }
    if f.seek(SeekFrom::End(0)).is_err() || f.write_all(&tail).is_err() {
        return false;
    }
    let new_size = size + tail.len() as u64;
    let riff = ((new_size - 8) as u32).to_le_bytes();
    f.seek(SeekFrom::Start(4)).is_ok() && f.write_all(&riff).is_ok()
}

/// The frames in the "data" chunk of a WAV file, -1 if it is not one.
pub fn wav_data_frames(path: &str) -> i64 {
    let Ok(mut f) = std::fs::File::open(path) else { return -1 };
    let mut head = [0u8; 12];
    if f.read_exact(&mut head).is_err() || &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return -1;
    }
    let mut align = 0u32;
    loop {
        let mut h = [0u8; 8];
        if f.read_exact(&mut h).is_err() {
            return -1;
        }
        let size = le32(&h[4..8]);
        if &h[0..4] == b"fmt " && size >= 16 {
            let mut fmt = [0u8; 16];
            if f.read_exact(&mut fmt).is_err() {
                return -1;
            }
            align = u32::from_le_bytes([fmt[12], fmt[13], 0, 0]);
            if f.seek(SeekFrom::Current((size - 16 + (size & 1)) as i64)).is_err() {
                return -1;
            }
            continue;
        }
        if &h[0..4] == b"data" {
            return if align > 0 { (size / align) as i64 } else { -1 };
        }
        if f.seek(SeekFrom::Current((size + (size & 1)) as i64)).is_err() {
            return -1;
        }
    }
}

/// What the export does after writing a WAV file: append `x`'s chunks.
pub fn append_wav_extras(path: &str, x: &WavExtras, sample_rate: f64) -> bool {
    if !x.loop_ && !x.acid && x.markers.is_empty() {
        return true;
    }
    let frames = wav_data_frames(path);
    if frames < 0 {
        return false;
    }
    append_wav_chunks(path, &wav_extra_chunks(x, sample_rate, frames))
}

// --- "Split mixer tracks" in one render -------------------------------------------------------------

/// Engine facts the pure planner cannot see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StemPlanInputs {
    /// The render projects stand-ins / frozen audio (`standins::hasAny` in the C++).
    pub standins_present: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StemTap {
    pub ok: bool,
    /// When not ok: what the stem's own render does differently.
    pub why: String,
    pub inputs: Vec<StemTapInput>,
    /// The stem render's delay compensation total (its export trims that much).
    pub latency: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StemTapInput {
    pub track: i32,
    pub level: f32,
    pub delay: i32,
}

fn acts_outside(slot: &EffectSlot) -> bool {
    match slot.kind {
        EffectKind::HardwareInsert
        | EffectKind::FormulaController
        | EffectKind::XyController
        | EffectKind::XyzController
        | EffectKind::ControlSurface
        | EffectKind::PeakController => true,
        EffectKind::Patcher => patcher_acts_outside(&slot.patcher),
        _ => false,
    }
}

// Patcher::usesHardwareIo: only a Hardware Insert node (recursively, non-generator nodes)
// makes a Patcher act outside its insert; other controllers inside it do not count here.
fn patcher_acts_outside(p: &lynx_core::song::mixer::PatcherDoc) -> bool {
    p.nodes.iter().any(|n| {
        !n.generator
            && (n.effect.kind == EffectKind::HardwareInsert
                || (n.effect.kind == EffectKind::Patcher && patcher_acts_outside(&n.effect.patcher)))
    })
}

fn sources_of(song: &Song, t: i32) -> Vec<i32> {
    let n = song.mixer.size() as i32;
    let mut out = Vec::new();
    for src in 1..n {
        if src == t {
            continue;
        }
        let mut feeds = song.routes(src, t);
        for fx in song.mixer[src as usize].effects.iter() {
            for o in 0..MAX_SLOT_SENDS {
                if !feeds {
                    feeds = lynx_core::song::mixer::slot_send_target(fx, o) == t;
                }
            }
        }
        if !feeds {
            for tap in fruity_sends_of(song, src) {
                feeds = feeds || tap.target == t;
            }
        }
        if feeds {
            out.push(src);
        }
    }
    for fx in song.mixer[t as usize].effects.iter() {
        let c = slot_connections(song, t, fx);
        for source in [
            fx.sidechain,
            fx.sidechain2,
            if c.routed { c.main_source } else { -1 },
            if c.routed { c.side_source } else { -1 },
        ] {
            if source > 0 && source < n && source != t {
                out.push(source);
            }
        }
    }
    out
}

fn closure_of(song: &Song, t: i32) -> Vec<bool> {
    let mut seen = vec![false; song.mixer.size()];
    let mut stack = vec![t];
    while let Some(u) = stack.pop() {
        for src in sources_of(song, u) {
            if !seen[src as usize] {
                seen[src as usize] = true;
                stack.push(src);
            }
        }
    }
    seen
}

fn vca_muted(song: &Song, track: i32) -> bool {
    let mut pending: Vec<usize> = song
        .vcas
        .iter()
        .enumerate()
        .filter(|(_, v)| v.members.contains(&track))
        .map(|(i, _)| i)
        .collect();
    let mut seen = vec![false; song.vcas.len()];
    while let Some(i) = pending.pop() {
        if seen[i] {
            continue;
        }
        seen[i] = true;
        let v = &song.vcas[i];
        if v.muted {
            return true;
        }
        if v.parent >= 0 && (v.parent as usize) < song.vcas.len() {
            pending.push(v.parent as usize);
        }
    }
    false
}

fn audible_in(song: &Song) -> Vec<bool> {
    let solo = song.solo_audible();
    let mut out = vec![true; song.mixer.size()];
    for t in 0..out.len().min(solo.len()) {
        out[t] = solo[t] && (t == 0 || !vca_muted(song, t as i32));
    }
    out
}

fn on_master(t: &AutomationTarget) -> bool {
    targets_insert(t) && t.index == 0
}

fn is_route_to_master(t: &AutomationTarget, from: i32) -> bool {
    t.kind == AutomationTargetKind::MixerSend && t.index == from && t.slot == 0
}

/// The plan of insert `track`'s stem from a render of `shared`.
pub fn plan_stem_tap(
    shared: &Song,
    track: i32,
    channel_latency: &[i32],
    slot_latency: &[Vec<i32>],
    sample_rate: f64,
    inputs: StemPlanInputs,
) -> StemTap {
    let mut out = StemTap::default();
    let fail = |out: &mut StemTap, why: &str| {
        out.ok = false;
        out.why = why.to_string();
        out.inputs.clear();
    };
    let n = shared.mixer.size() as i32;
    if track <= 0 || track >= n {
        fail(&mut out, "not an insert");
        return out;
    }
    if shared.mixer.iter().any(|m| m.solo) {
        fail(&mut out, "a solo in the shared render");
        return out;
    }
    if inputs.standins_present {
        fail(&mut out, "stand-ins or frozen channels");
        return out;
    }
    if shared.mixer[track as usize].muted {
        fail(&mut out, "the insert is muted (its own render plays it)");
        return out;
    }
    if shared.mixer.iter().any(|m| m.current && !m.effects.is_empty()) {
        fail(&mut out, "the Current track");
        return out;
    }

    let other_automation = shared.automations.iter().any(|a| {
        let t = a.target;
        match t.kind {
            AutomationTargetKind::ChannelVolume | AutomationTargetKind::ChannelPan => {
                t.index >= 0 && (t.index as usize) < shared.channels.size()
            }
            AutomationTargetKind::MixerVolume | AutomationTargetKind::MixerPan => t.index > 0 && t.index < n,
            _ => false,
        }
    });
    for a in shared.automations.iter() {
        if on_master(&a.target) && !other_automation {
            fail(&mut out, "the Master is automated (the song's only automation)");
            return out;
        }
    }
    for p in &shared.patterns {
        for lane in &p.events {
            if on_master(&lane.target) {
                fail(&mut out, "the Master has pattern events");
                return out;
            }
        }
    }
    for m in &shared.modulators {
        for r in &m.routes {
            if on_master(&r.target) {
                fail(&mut out, "the Master is modulated");
                return out;
            }
        }
    }
    for fx in shared.mixer[0].effects.iter() {
        if acts_outside(fx) {
            fail(&mut out, "a controller on the Master");
            return out;
        }
    }
    for u in 0..n {
        for tap in fruity_sends_of(shared, u) {
            if tap.target == 0 {
                fail(&mut out, "a slot sends to the Master");
                return out;
            }
        }
    }
    if !fruity_sends_of(shared, 0).is_empty() {
        fail(&mut out, "the Master sends");
        return out;
    }

    let stem = Song::make_bounce_song(shared, track);
    let heard_shared = audible_in(shared);
    let heard_stem = audible_in(&stem);

    for u in 1..n {
        if heard_shared[u as usize] != heard_stem[u as usize] {
            for fx in shared.mixer[u as usize].effects.iter() {
                if acts_outside(fx) {
                    fail(&mut out, "a controller on an insert the stem render silences");
                    return out;
                }
            }
        }
    }

    let mut feeds_master = vec![false; n as usize];
    for u in 1..n {
        let m = &stem.mixer[u as usize];
        if !m.to_master || m.muted || !heard_stem[u as usize] {
            continue;
        }
        feeds_master[u as usize] = true;
        let reach = closure_of(shared, u);
        if reach[u as usize] {
            fail(&mut out, "a loop in the routing");
            return out;
        }
        if u != track && reach[track as usize] {
            fail(&mut out, "an insert fed by this one also goes to the Master");
            return out;
        }
        for m2 in 1..n {
            if reach[m2 as usize] && heard_shared[m2 as usize] != heard_stem[m2 as usize] {
                out.ok = false;
                out.inputs.clear();
                out.why = format!(
                    "insert {m2} ({}) reaches insert {u} (a side-chain or a connection), and the stem's own render silences it",
                    shared.mixer[m2 as usize].name
                );
                return out;
            }
        }
        if !heard_shared[u as usize] {
            fail(&mut out, "an input silenced in the shared render");
            return out;
        }
        for a in shared.automations.iter() {
            if is_route_to_master(&a.target, u) {
                fail(&mut out, "an automated route to the Master");
                return out;
            }
        }
        for p in &shared.patterns {
            for lane in &p.events {
                if is_route_to_master(&lane.target, u) {
                    fail(&mut out, "an automated route to the Master");
                    return out;
                }
            }
        }
        for mo in &shared.modulators {
            for r in &mo.routes {
                if is_route_to_master(&r.target, u) {
                    fail(&mut out, "a modulated route to the Master");
                    return out;
                }
            }
        }
    }

    let plan_shared = compute_pdc(shared, channel_latency, slot_latency, sample_rate, -1);
    let plan_stem = compute_pdc(&stem, channel_latency, slot_latency, sample_rate, -1);
    for c in 0..shared.channels.size() {
        let t = shared.channels[c].mixer_track.clamp(0, (n - 1).max(0));
        if t == 0
            && c < plan_shared.channel_delay.len()
            && c < plan_stem.channel_delay.len()
            && plan_shared.channel_delay[c] != plan_stem.channel_delay[c]
        {
            fail(&mut out, "the Master's own channels are compensated differently");
            return out;
        }
    }
    if plan_stem.total != plan_shared.total
        && shared.channels.iter().any(|c| {
            c.instrument == lynx_core::song::channel::InstrumentKind::Vfx
                || c.instrument == lynx_core::song::channel::InstrumentKind::Patcher
        })
    {
        fail(&mut out, "a VFX channel and another latency");
        return out;
    }

    for u in stem.mixer_order() {
        if u > 0 && u < n && feeds_master[u as usize] {
            let delays = &plan_stem.send_delay[u as usize];
            out.inputs.push(StemTapInput {
                track: u,
                level: stem.mixer[u as usize].master_level,
                delay: delays.first().copied().unwrap_or(0),
            });
        }
    }
    out.latency = plan_stem.total;
    out.ok = true;
    out
}

struct DelayLine {
    left: Vec<f32>,
    right: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    fn new(delay: i32) -> Self {
        Self { left: vec![0.0; delay.max(0) as usize], right: vec![0.0; delay.max(0) as usize], pos: 0 }
    }

    fn mix_into(&mut self, in_left: &[f32], in_right: &[f32], level: f32, out_left: &mut [f32], out_right: &mut [f32], n: usize) {
        let len = self.left.len();
        if len == 0 {
            for i in 0..n {
                out_left[i] += in_left[i] * level;
                out_right[i] += in_right[i] * level;
            }
            return;
        }
        for i in 0..n {
            out_left[i] += self.left[self.pos] * level;
            out_right[i] += self.right[self.pos] * level;
            self.left[self.pos] = in_left[i];
            self.right[self.pos] = in_right[i];
            self.pos = (self.pos + 1) % len;
        }
    }
}

/// What a stem render's Master adds up, made from the taps of the shared render.
pub struct StemMixer {
    plan: StemTap,
    lines: Vec<Option<DelayLine>>,
}

impl StemMixer {
    pub fn new(plan: StemTap) -> Self {
        let lines = plan.inputs.iter().map(|i| if i.delay > 0 { Some(DelayLine::new(i.delay)) } else { None }).collect();
        Self { plan, lines }
    }

    /// `tap_left / tap_right` are indexed like `plan.inputs`.
    pub fn mix(
        &mut self,
        master_left: Option<&[f32]>,
        master_right: Option<&[f32]>,
        tap_left: &[&[f32]],
        tap_right: &[&[f32]],
        out_left: &mut [f32],
        out_right: &mut [f32],
        n: usize,
    ) {
        for i in 0..n {
            out_left[i] = master_left.map(|m| m[i]).unwrap_or(0.0);
            out_right[i] = master_right.map(|m| m[i]).unwrap_or(0.0);
        }
        for (k, input) in self.plan.inputs.iter().enumerate() {
            let level = input.level;
            let left = tap_left[k];
            let right = tap_right[k];
            match &mut self.lines[k] {
                Some(line) => line.mix_into(left, right, level, out_left, out_right, n),
                None => {
                    for i in 0..n {
                        out_left[i] += left[i] * level;
                        out_right[i] += right[i] * level;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export_options::Options;

    #[test]
    fn wav_chunks_round_trip() {
        let x = WavExtras {
            loop_: true,
            music_frames: 4800,
            acid: true,
            tempo: 120.0,
            numerator: 4,
            denominator: 4,
            markers: vec![Cue { frame: 10, name: "Verse".into() }, Cue { frame: 20, name: String::new() }],
        };
        let chunks = wav_extra_chunks(&x, 48000.0, 9600);
        assert!(chunks.windows(4).any(|w| w == b"smpl"));
        assert!(chunks.windows(4).any(|w| w == b"acid"));
        assert!(chunks.windows(4).any(|w| w == b"cue "));
        assert!(chunks.windows(4).any(|w| w == b"LIST"));
        assert!(chunks.windows(4).any(|w| w == b"tlst"));
        assert!(chunks.windows(4).any(|w| w == b"labl"));
    }

    #[test]
    fn fpc_pad_outputs_feed_stem_tracks() {
        use lynx_core::cowvector::CowVector;
        use lynx_core::song::channel::{ChannelDef, InstrumentKind};
        let mut kit = lynx_core_d::fpc::Kit::default();
        let mut pad = lynx_core_d::fpc::Pad::default();
        pad.output = 2; // no layers: the C++ counts every pad output
        kit.pads.push(pad);
        let mut s = Song::default();
        s.mixer.resize(4, Default::default());
        s.channels.push(ChannelDef {
            instrument: InstrumentKind::Fpc,
            mixer_track: 1,
            plugin_state: CowVector::from_vec(lynx_core_d::fpc::write(&kit)),
            ..Default::default()
        });
        assert_eq!(stem_tracks(&s), vec![1, 3]);
    }

    #[test]
    fn stem_tap_refuses_what_the_stem_render_cannot_reproduce() {
        let mut s = Song::default();
        s.mixer.resize(3, Default::default());
        assert_eq!(plan_stem_tap(&s, 0, &[], &[], 44100.0, StemPlanInputs::default()).why, "not an insert");
        s.mixer.edit()[1].solo = true;
        assert_eq!(plan_stem_tap(&s, 1, &[], &[], 44100.0, StemPlanInputs::default()).why, "a solo in the shared render");
        s.mixer.edit()[1].solo = false;
        s.mixer.edit()[1].muted = true;
        assert_eq!(
            plan_stem_tap(&s, 1, &[], &[], 44100.0, StemPlanInputs::default()).why,
            "the insert is muted (its own render plays it)"
        );
    }

    #[test]
    fn stem_mixer_sums_its_taps_with_their_delays() {
        let plan = StemTap {
            ok: true,
            why: String::new(),
            inputs: vec![
                StemTapInput { track: 1, level: 0.5, delay: 0 },
                StemTapInput { track: 2, level: 1.0, delay: 2 },
            ],
            latency: 2,
        };
        let mut mixer = StemMixer::new(plan);
        let master = [1.0f32, 1.0, 1.0];
        let tap1 = [2.0f32, 2.0, 2.0];
        let tap2 = [9.0f32, 9.0, 9.0];
        let mut left = [0.0f32; 3];
        let mut right = [0.0f32; 3];
        mixer.mix(Some(&master), Some(&master), &[&tap1, &tap2], &[&tap1, &tap2], &mut left, &mut right, 3);
        // tap 2 is delayed by two samples: it first appears in the third block
        assert_eq!(left, [2.0, 2.0, 11.0]);
        assert_eq!(right, left);
    }

    #[test]
    fn section_names() {
        assert_eq!(section_base_name("Song", 2, 9, "Verse"), "Song - 02 Verse");
        assert_eq!(section_base_name("Song", 2, 100, "A/B"), "Song - 002 A_B");
    }

    #[test]
    fn export190ap_markers_cut_the_song() {
        let mut song = Song::default();
        song.mode = PlayMode::Song;
        song.playlist.clear();
        let bar = lynx_core::song::meter::PPQ * song.beats_per_bar as i64;
        song.playlist.push(Clip { pattern: 0, start: 0, length: 8 * bar, ..Default::default() });
        let add = |s: &mut Song, at_bar: i32, name: &str, action: i32, numerator: i32| {
            s.markers().push(Marker {
                tick: (at_bar - 1) as i64 * bar,
                name: name.into(),
                action,
                numerator,
                ..Default::default()
            });
        };
        add(&mut song, 1, "Intro", Marker::NONE, 0);
        add(&mut song, 3, "Verse", Marker::NONE, 0);
        add(&mut song, 4, "3/4", Marker::TIME_SIGNATURE, 3);
        add(&mut song, 5, "", Marker::NONE, 0);
        add(&mut song, 7, "Drop: A/B?", Marker::NONE, 0);
        add(&mut song, 7, "Second marker at the drop", Marker::NONE, 0);
        add(&mut song, 20, "After the end", Marker::NONE, 0);
        assert_eq!(song.song_length(), 8 * bar);

        let sections = marker_sections(&song);
        assert_eq!(sections.len(), 4);
        assert_eq!(sections[0], Section { name: "Intro".into(), start: 0, end: 2 * bar });
        assert_eq!(sections[1], Section { name: "Verse".into(), start: 2 * bar, end: 4 * bar });
        assert!(sections[2].name.starts_with("Marker "));
        assert_eq!((sections[2].start, sections[2].end), (4 * bar, 6 * bar));
        assert_eq!(sections[3], Section { name: "Drop: A/B?".into(), start: 6 * bar, end: 8 * bar });
        let mut at = 0;
        for s in &sections {
            assert_eq!(s.start, at);
            assert!(s.end > s.start);
            at = s.end;
        }
        assert_eq!(at, song.song_length());

        let mut o = Options::default();
        o.sections = true;
        o.loops = 3;
        assert!(exports_sections(&song, &o));
        let each = section_options(o.clone());
        assert_eq!((each.range, each.loops, each.sections), (Range::Selection, 1, false));
        let mut total = 0;
        for section in marker_sections(&song) {
            let part = make_section_song(&song, &section);
            assert!(has_selection(&part));
            let (render, music, one) = make_render_song(&part, &each, 0);
            assert_eq!(music, section.end - section.start);
            assert_eq!(one, music);
            assert_eq!(render.song_length(), music);
            total += music;
        }
        assert_eq!(total, 8 * bar);

        let mut pattern = o.clone();
        pattern.range = Range::Pattern;
        assert!(!exports_sections(&song, &pattern));
        let mut master = o.clone();
        master.master = true;
        assert!(!exports_sections(&song, &master));
        song.markers().clear();
        assert!(!exports_sections(&song, &o));
    }

    #[test]
    fn current_track_is_the_last_marked_insert() {
        // MixerOps::currentTrack scans from the end, t > 0 only, else -1.
        let mut s = Song::default();
        s.mixer.resize(4, Default::default());
        assert_eq!(current_track(&s), -1);
        s.mixer.edit()[0].current = true;
        assert_eq!(current_track(&s), -1);
        s.mixer.edit()[1].current = true;
        s.mixer.edit()[3].current = true;
        assert_eq!(current_track(&s), 3);
        let mut o = Options::default();
        o.stems = Stems::MixerTracks;
        o.stems_include_current = true;
        assert!(includes_current_stem(&s, &o));
        // WavExtras defaults match the C++ header (120 BPM, 4/4).
        let x = WavExtras::default();
        assert_eq!((x.tempo, x.numerator, x.denominator), (120.0, 4, 4));
    }

    #[test]
    fn patcher_only_counts_hardware_io_as_acting_outside() {
        // C++ actsOutside(patcher) is Patcher::usesHardwareIo: a Peak Controller inside a
        // Patcher on the Master does not refuse the tap; a Hardware Insert does.
        let mut s = Song::default();
        s.mixer.resize(3, Default::default());
        let mut node = lynx_core::song::mixer::PatchNode::default();
        node.effect.kind = EffectKind::PeakController;
        let mut patcher_slot = EffectSlot { kind: EffectKind::Patcher, ..Default::default() };
        patcher_slot.patcher.nodes.push(node);
        s.mixer.edit()[0].effects.push(patcher_slot);
        let plan = plan_stem_tap(&s, 1, &[], &[], 44100.0, StemPlanInputs::default());
        assert_ne!(plan.why, "a controller on the Master");
        let mut node = lynx_core::song::mixer::PatchNode::default();
        node.effect.kind = EffectKind::HardwareInsert;
        s.mixer.edit()[0].effects.edit()[0].patcher.nodes = vec![node].into();
        let plan = plan_stem_tap(&s, 1, &[], &[], 44100.0, StemPlanInputs::default());
        assert_eq!(plan.why, "a controller on the Master");
    }

    #[test]
    fn selection_and_spans() {
        let mut s = Song::default();
        assert!(!has_selection(&s));
        s.loop_start = 10;
        s.loop_end = 20;
        assert!(has_selection(&s));
        let spans = export_spans(&s);
        assert!(!spans.is_empty());
    }

    #[test]
    fn render_song_repeats_and_tail() {
        let mut s = Song::default();
        s.patterns.clear();
        s.playlist = Default::default();
        s.patterns.push(lynx_core::song::pattern::Pattern::default());
        let mut c = Clip::default();
        c.length = 100;
        s.playlist.push(c);
        let mut o = Options::default();
        o.loops = 2;
        let (render, music, one) = make_render_song(&s, &o, 50);
        assert_eq!(one, music / 2);
        assert!(render.playlist.iter().any(|c| c.start >= music));
        assert!(render.playlist.iter().any(|c| c.start == music));
    }
}
