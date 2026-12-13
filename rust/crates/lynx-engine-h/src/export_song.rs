//! The song- and mixer-walking half of the export options. Port of the `Song` parts of
//! `src/core/ExportOptions.cpp`: the range to render, marker spans, sections, stems, the file count and
//! MIDI export notes.
//!
//! Uses the `Song` model and helpers from `lynx-core` (`make_export_song`, `split_clip`, Pattern Blocks,
//! markers, sections, mixer routes). The engine-side stem planning (`planStemTap` / `StemMixer`) needs
//! the rack renderer and is not here; see PORTING.md.

use std::collections::BTreeSet;

use lynx_core::cowvector::CowVector;
use lynx_core::song::clip::{Clip, ClipKind, split_clip, stretched_clips_loop};
use lynx_core::song::marker::Marker;
use lynx_core::song::markerplan::{JumpKind, make_marker_plan, markers};
use lynx_core::song::note::Note;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::patternblocks;
use lynx_core::song::project::PlayMode;
use lynx_core::song::song::{Song, fruity_sends_of};

use crate::export_options::{Options, Range, Stems};

/// A stretch of the song between two markers (or sections).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub start: i64,
    pub end: i64,
}

/// The selection exists (a loop region set and inside the song).
pub fn has_selection(song: &Song) -> bool {
    song.loop_end > song.loop_start && song.loop_start >= 0
}

/// The spans [from, to) of the song an export plays, with LYNX's =START / =END markers applied (#304).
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
        let last = spans.len() - 1;
        spans[last].1 = spans[last].1.max(stop);
    }
    let mut cut = Vec::new();
    for (a, b) in &spans {
        if (*b).min(stop) > (*a).max(start) {
            cut.push(((*a).max(start), (*b).min(stop)));
        }
    }
    if cut.is_empty() {
        cut.push((start, start));
    }
    cut
}

/// FL's marker actions alone (Start marker, Marker skips), before LYNX's =START / =END cut them.
pub fn export_spans_fl_actions(song: &Song) -> Vec<(i64, i64)> {
    let end = song.song_length();
    if !song.export_markers || end <= 0 {
        return vec![(0, end.max(0))];
    }
    let plan = make_marker_plan(song, false);
    let mut spans = Vec::new();
    let mut pos = plan.start.clamp(0, end);
    let mut jumped = false;
    let mut guard = 0;
    while guard <= lynx_core::song::markerplan::MAX_JUMPS as i32 && pos < end {
        guard += 1;
        let mut next = None;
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

/// Copy of `song` ready to render: song mode, no loop region, the range repeated `loops` times and an empty
/// tail after it. `music_ticks` gets the music's length, `loop_ticks` one pass.
pub fn make_render_song(song: &Song, o: &Options, tail_ticks: i64) -> (Song, i64, i64) {
    let mut base = song.clone();
    if patternblocks::active(&base) {
        patternblocks::expand_song(&mut base);
    }
    base.audition_lane = -1;
    base.audition_comp = -1;
    let length;

    let spans = if o.range == Range::Song { export_spans(&base) } else { Vec::new() };
    let range_markers = o.range == Range::Song && (markers::range_marker_start(&base) >= 0 || markers::range_marker_end(&base) >= 0);
    let follows_markers =
        spans.len() > 1 || (spans.len() == 1 && spans[0].0 > 0) || range_markers;

    if (o.range == Range::Selection && has_selection(&base)) || follows_markers {
        let pieces = if follows_markers { spans } else { vec![(base.loop_start, base.loop_end)] };
        let mut cropped = Vec::new();
        let mut ordered: Vec<Clip> = base.playlist.iter().cloned().collect();
        ordered.sort_by_key(|c| c.start); // stable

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
                    split_clip(&mut clip, to, 0);
                }
                clip.start += at - from;
                cropped.push(clip);
            }
            at += to - from;
        }
        base.playlist = CowVector::from_vec(cropped);
        base.mode = PlayMode::Song;
        let (made, _) = Song::make_export_song(&base, true, 0);
        base = made;
        length = at;

        if base.playlist.is_empty() {
            base.patterns.push(Pattern { name: "(silence)".to_owned(), ..Default::default() });
            let silent = Clip { pattern: base.patterns.len() as i32 - 1, length, ..Default::default() };
            base.playlist.push(silent);
        }
    } else {
        let whole = o.range == Range::Song || o.range == Range::Selection;
        let (made, music) = Song::make_export_song(&base, whole, 0);
        base = made;
        length = music;
    }
    base.audition_lane = -1;
    base.audition_comp = -1;

    let length = length.max(1);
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
        base.patterns.push(Pattern { name: "(tail)".to_owned(), ..Default::default() });
        let tail = Clip {
            pattern: base.patterns.len() as i32 - 1,
            start: music_ticks,
            length: tail_ticks + base.bar_ticks(),
            ..Default::default()
        };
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
        for c in base.channels.edit().iter_mut() {
            c.max_polyphony = 0;
        }
    }

    // The rendered song plays straight through: marker actions act only while playing live.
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

/// The inserts that get sound: a channel goes to them or another insert sends to them (Master excluded).
pub fn stem_tracks(song: &Song) -> Vec<i32> {
    let n = song.mixer.size() as i32;
    let mut fed: BTreeSet<i32> = BTreeSet::new();
    for c in song.channels.iter() {
        if c.instrument == lynx_core::song::channel::InstrumentKind::Patcher {
            for (k, route) in c.patcher.output_tracks.iter().enumerate() {
                fed.insert(if *route >= 0 { *route } else { c.mixer_track + k as i32 + 1 });
            }
        }
        // shortcut: a hosted plugin's extra outputs and FPC pad outputs are not in the Song model, so they are not
        // counted as feeding an insert; add them here when the model has them.
    }
    for src in 1..n {
        for tap in fruity_sends_of(song, src) {
            fed.insert(tap.target);
        }
    }

    let mut out = Vec::new();
    for t in 1..n {
        let mut used = fed.contains(&t) || song.channels.iter().any(|c| c.mixer_track == t);
        let mut src = 1;
        while src < n && !used {
            used = src != t && song.routes(src, t);
            src += 1;
        }
        if used {
            out.push(t);
        }
    }
    out
}

/// The inserts of `only` (each once, sorted); empty = `stem_tracks`.
pub fn stem_tracks_only(song: &Song, only: &[i32]) -> Vec<i32> {
    if only.is_empty() {
        return stem_tracks(song);
    }
    let mut out: Vec<i32> = only.iter().copied().filter(|t| *t > 0 && *t < song.mixer.size() as i32).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Channels that play something in the range: notes in a pattern placed in the Playlist, or an audio clip.
pub fn stem_channels(song: &Song, range: Range) -> Vec<i32> {
    let mut expanded = song.clone();
    if patternblocks::active(&expanded) {
        patternblocks::expand_song(&mut expanded);
    }
    let song = &expanded;
    let mut used: BTreeSet<i32> = BTreeSet::new();
    fn add_pattern(song: &Song, used: &mut BTreeSet<i32>, p: i32) {
        if p < 0 || p >= song.patterns.len() as i32 {
            return;
        }
        for n in song.patterns[p as usize].notes.iter() {
            used.insert(n.channel);
        }
    }

    if range == Range::Pattern || song.playlist.is_empty() {
        add_pattern(song, &mut used, song.current_pattern);
    } else {
        for c in song.playlist.iter() {
            if c.muted || song.is_track_muted(c.track) {
                continue;
            }
            match c.kind {
                ClipKind::Pattern => add_pattern(song, &mut used, c.pattern),
                ClipKind::Audio => {
                    used.insert(c.channel);
                }
                _ => {}
            }
        }
    }

    used.into_iter()
        .filter(|c| *c >= 0 && *c < song.channels.size() as i32 && !song.channels[*c as usize].muted)
        .collect()
}

/// Copy of the song where only `channel` plays; `dry` drops its insert's sends and routes it to the Master.
pub fn make_channel_stem_song(song: &Song, channel: i32, dry: bool) -> Song {
    let mut out = song.clone();
    for c in 0..out.channels.size() {
        if c as i32 != channel {
            out.channels.edit()[c].muted = true;
        }
    }
    if dry && channel >= 0 && channel < out.channels.size() as i32 {
        let t = out.channels[channel as usize].mixer_track;
        if t > 0 && t < out.mixer.size() as i32 {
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

/// The song's sections: the plain Playlist markers cut the arrangement from its start to its end.
pub fn marker_sections(song: &Song) -> Vec<Section> {
    let mut out = Vec::new();
    let end = song.song_length();
    if end <= 0 {
        return out;
    }
    let mut cuts: Vec<(i64, String)> = Vec::new();
    for (i, m) in song.markers_ref().iter().enumerate() {
        let index = i + 1;
        if m.action != Marker::NONE || m.is_signature() || m.tick < 0 || m.tick >= end {
            continue;
        }
        cuts.push((m.tick, if m.name.is_empty() { format!("Marker {index}") } else { m.name.clone() }));
    }
    cuts.sort_by_key(|c| c.0); // stable
    cuts.dedup_by_key(|c| c.0);
    if cuts.is_empty() {
        return out;
    }
    if cuts[0].0 > 0 {
        out.push(Section { name: "Start".to_owned(), start: 0, end: cuts[0].0 });
    }
    for (i, cut) in cuts.iter().enumerate() {
        out.push(Section {
            name: cut.1.clone(),
            start: cut.0,
            end: if i + 1 < cuts.len() { cuts[i + 1].0 } else { end },
        });
    }
    out
}

/// The song with `section` as its time selection.
pub fn make_section_song(song: &Song, section: &Section) -> Song {
    let mut copy = song.clone();
    copy.loop_start = section.start;
    copy.loop_end = section.end;
    copy
}

/// Whether an export with `o` is split by sections.
pub fn exports_sections(song: &Song, o: &Options) -> bool {
    (o.sections || o.song_sections) && o.range == Range::Song && !o.master && !export_sections(song, o).is_empty()
}

/// The Sections lane's sections, in song order.
pub fn lane_sections(song: &Song) -> Vec<Section> {
    let mut out = Vec::new();
    for s in song.sections_ref() {
        if s.length > 0 {
            out.push(Section {
                name: if s.name.is_empty() { format!("Section {}", out.len() + 1) } else { s.name.clone() },
                start: s.start,
                end: s.end(),
            });
        }
    }
    out
}

/// The sections an export with `o` writes (empty: one file).
pub fn export_sections(song: &Song, o: &Options) -> Vec<Section> {
    if o.song_sections {
        lane_sections(song)
    } else if o.sections {
        marker_sections(song)
    } else {
        Vec::new()
    }
}

/// The Mixer's Current track: the last insert marked current, or −1 (MixerOps::currentTrack).
pub fn current_track(song: &Song) -> i32 {
    for t in (1..song.mixer.size() as i32).rev() {
        if song.mixer[t as usize].current {
            return t;
        }
    }
    -1
}

/// FL's "Current" stem box: on, mixer-track stems, and a Current track set (ExportOptions.cpp).
pub fn includes_current_stem(song: &Song, o: &Options) -> bool {
    o.stems_include_current && o.stems == Stems::MixerTracks && current_track(song) > 0
}

/// The song whose render is the Current stem: the Current track's effects move onto `source`
/// (0 = the Master, while the Master or the Current track itself is selected), then that source's bounce.
pub fn current_stem_song(song: &Song, source: i32) -> Song {
    let c = current_track(song);
    let mut out = song.clone();
    if c <= 0 {
        return out;
    }
    let src = if source <= 0 || source == c || source >= song.mixer.size() as i32 { 0 } else { source };
    let fx: Vec<_> = song.mixer[c as usize].effects.iter().cloned().collect();
    for e in fx {
        if out.mixer[src as usize].effects.size() < lynx_core::song::mixer::MAX_EFFECT_SLOTS {
            out.mixer.edit()[src as usize].effects.push(e);
        }
    }
    out.mixer.edit()[c as usize].effects.clear();
    if src > 0 { Song::make_bounce_song(&out, src) } else { out }
}

/// How many files an export writes with `o`: one per format, times the stems (and the full mix), times the sections.
pub fn file_count(song: &Song, o: &Options, only_tracks: &[i32]) -> i32 {
    let per_render = crate::export_options::formats_of(o).len() as i32;
    let parts = |s: &Song, with: &Options| -> i32 {
        if with.stems == Stems::None {
            return 1;
        }
        let stems = if with.stems == Stems::MixerTracks {
            stem_tracks_only(s, only_tracks).len() as i32
        } else {
            stem_channels(s, with.range).len() as i32
        };
        stems + i32::from(with.stems_include_master) + i32::from(includes_current_stem(s, with))
    };
    if !exports_sections(song, o) {
        return parts(song, o) * per_render;
    }
    let mut files = 0;
    for section in export_sections(song, o) {
        files += parts(&make_section_song(song, &section), &crate::export_options::section_options(o.clone()));
    }
    files * per_render
}

// --- MIDI export notes --------------------------------------------------------------------------

fn clip_plays_in_song(song: &Song, clip: &Clip, zone_end: i64) -> bool {
    if song.audition_lane >= 0 {
        if clip.track == song.audition_comp {
            return false;
        }
        if clip.track != song.audition_lane && (clip.muted || song.is_track_muted(clip.track)) {
            return false;
        }
    } else if clip.muted || song.is_track_muted(clip.track) {
        return false;
    }
    clip.start >= zone_end
}

/// Where a later clip of the same pattern takes over from `clip_index` (FL's pattern clip takeover).
pub fn pattern_clip_stops_at(song: &Song, clip_index: usize) -> i64 {
    const NEVER: i64 = i64::MAX;
    if !song.pattern_clip_takeover || clip_index >= song.playlist.size() {
        return NEVER;
    }
    let clip = &song.playlist[clip_index];
    if clip.kind != ClipKind::Pattern {
        return NEVER;
    }
    let zone_end = song.performance_zone_end();
    let mut stops = NEVER;
    for (i, d) in song.playlist.iter().enumerate() {
        if i == clip_index || d.kind != ClipKind::Pattern || d.pattern != clip.pattern || d.length <= 0 {
            continue;
        }
        if d.start < clip.start || (d.start == clip.start && (i as i32) < clip_index as i32) || d.start >= stops {
            continue;
        }
        if clip_plays_in_song(song, d, zone_end) {
            stops = d.start;
        }
    }
    stops
}

/// The notes FL's "MIDI file..." export writes: each pattern clip's part of its pattern, placed, cut at the
/// clip's end, muted clips / notes / tracks left out; sorted.
pub fn midi_export_notes(song: &Song) -> Vec<Note> {
    let mut expanded = song.clone();
    if patternblocks::active(&expanded) {
        patternblocks::expand_song(&mut expanded);
    }
    let song = &expanded;
    let mut out: Vec<Note> = Vec::new();

    if song.mode == PlayMode::Song {
        for (clip_index, c) in song.playlist.iter().enumerate() {
            if c.kind != ClipKind::Pattern
                || c.muted
                || c.length <= 0
                || (c.track >= 0 && c.track < song.playlist_tracks.len() as i32 && song.playlist_tracks[c.track as usize].muted)
                || c.pattern < 0
                || c.pattern >= song.patterns.len() as i32
            {
                continue;
            }
            let pattern = &song.patterns[c.pattern as usize];
            let period = pattern.effective_length(song.meter()).max(1);
            let repeats = stretched_clips_loop() && c.offset + c.length > period;
            let stops_at = pattern_clip_stops_at(song, clip_index);
            let first_pass = if repeats { c.offset / period } else { 0 };
            let last_pass = if repeats { (c.offset + c.length - 1) / period } else { 0 };
            for pass in first_pass..=last_pass {
                for n in pattern.notes.iter().cloned() {
                    if repeats && n.start >= period {
                        continue;
                    }
                    let at = n.start + if repeats { pass * period } else { 0 };
                    if n.muted || at < c.offset || at >= c.offset + c.length {
                        continue;
                    }
                    let mut n = n;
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

    let no_pattern_clip =
        song.mode != PlayMode::Song || !song.playlist.iter().any(|c| c.kind == ClipKind::Pattern);
    if out.is_empty() && no_pattern_clip && song.current_pattern >= 0 && song.current_pattern < song.patterns.len() as i32 {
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
    use lynx_core::song::meter::PPQ;

    fn section_song(marker_at_start: bool) -> Song {
        let mut s = Song::make_default();
        let bar = PPQ * s.beats_per_bar as i64;
        s.mode = PlayMode::Song;
        s.playlist.clear();
        s.playlist.push(Clip { pattern: 0, start: 0, length: 8 * bar, ..Default::default() });
        let add = |s: &mut Song, at_bar: i32, name: &str, action: i32, numerator: i32| {
            let m = Marker { tick: (at_bar - 1) as i64 * bar, name: name.to_owned(), action, numerator, ..Default::default() };
            s.add_marker(m);
        };
        if marker_at_start {
            add(&mut s, 1, "Intro", Marker::NONE, 0);
        }
        add(&mut s, 3, "Verse", Marker::NONE, 0);
        add(&mut s, 4, "3/4", Marker::TIME_SIGNATURE, 3);
        add(&mut s, 5, "", Marker::NONE, 0);
        add(&mut s, 7, "Drop: A/B?", Marker::NONE, 0);
        add(&mut s, 7, "Second marker at the drop", Marker::NONE, 0);
        add(&mut s, 20, "After the end", Marker::NONE, 0);
        s
    }

    // exportsections190ap_markers_cut_the_song
    #[test]
    fn exportsections190ap_markers_cut_the_song() {
        let song = section_song(true);
        let bar = PPQ * song.beats_per_bar as i64;
        assert_eq!(song.song_length(), 8 * bar);
        let sections = marker_sections(&song);
        assert_eq!(sections.len(), 4);
        assert_eq!(sections[0], Section { name: "Intro".into(), start: 0, end: 2 * bar });
        assert_eq!(sections[1], Section { name: "Verse".into(), start: 2 * bar, end: 4 * bar });
        assert!(sections[2].name.starts_with("Marker "));
        assert_eq!(sections[2].start, 4 * bar);
        assert_eq!(sections[2].end, 6 * bar);
        assert_eq!(sections[3], Section { name: "Drop: A/B?".into(), start: 6 * bar, end: 8 * bar });
        let mut at = 0;
        for s in &sections {
            assert_eq!(s.start, at);
            assert!(s.end > s.start);
            at = s.end;
        }
        assert_eq!(at, song.song_length());

        let late = marker_sections(&section_song(false));
        assert_eq!(late.len(), 4);
        assert_eq!(late[0], Section { name: "Start".into(), start: 0, end: 2 * bar });
        assert_eq!(late[1].name, "Verse");

        let mut plain = song.clone();
        plain.markers().clear();
        assert!(marker_sections(&plain).is_empty());
        assert!(marker_sections(&Song::default()).is_empty());
    }

    // exportsections190ap_each_section_renders_as_a_selection
    #[test]
    fn exportsections190ap_each_section_renders_as_a_selection() {
        let song = section_song(true);
        let bar = PPQ * song.beats_per_bar as i64;
        let mut o = Options::default();
        o.sections = true;
        o.loops = 3;
        assert!(exports_sections(&song, &o));
        let each = crate::export_options::section_options(o.clone());
        assert_eq!(each.range, Range::Selection);
        assert_eq!(each.loops, 1);
        assert!(!each.sections);
        let mut total = 0;
        for section in marker_sections(&song) {
            let part = make_section_song(&song, &section);
            assert!(has_selection(&part));
            assert_eq!(part.loop_start, section.start);
            assert_eq!(part.loop_end, section.end);
            let (render, music, lp) = make_render_song(&part, &each, 0);
            assert_eq!(music, section.end - section.start);
            assert_eq!(lp, music);
            assert_eq!(render.song_length(), music);
            total += music;
            assert_eq!(part.playlist, song.playlist);
            assert_eq!(part.channels, song.channels);
        }
        assert_eq!(total, 8 * bar);

        assert!(!Options::default().sections);
        assert!(!exports_sections(&song, &Options::default()));
        let mut pattern = o.clone();
        pattern.range = Range::Pattern;
        assert!(!exports_sections(&song, &pattern));
        let mut master = o.clone();
        master.master = true;
        assert!(!exports_sections(&song, &master));
        let mut plain = song.clone();
        plain.markers().clear();
        assert!(!exports_sections(&plain, &o));
    }

    // exportsections190ap_file_names_and_counts
    #[test]
    fn exportsections190ap_file_names_and_counts() {
        use crate::export_options::{Format, section_base_name, stem_file_name};
        assert_eq!(section_base_name("Song", 1, 4, "Intro"), "Song - 01 Intro");
        assert_eq!(section_base_name("Song", 4, 4, "Drop: A/B?"), "Song - 04 Drop_ A_B_");
        assert_eq!(section_base_name("Song", 12, 12, "  Outro. "), "Song - 12 Outro");
        assert_eq!(section_base_name("Song", 7, 120, "x"), "Song - 007 x");
        assert_eq!(section_base_name("Song", 2, 3, ""), "Song - 02");
        assert_eq!(stem_file_name(&section_base_name("Song", 2, 4, "Verse"), 3, "Bass", ".wav"), "Song - 02 Verse - 3 Bass.wav");

        let song = section_song(true);
        let mut o = Options::default();
        assert_eq!(file_count(&song, &o, &[]), 1);
        o.sections = true;
        assert_eq!(file_count(&song, &o, &[]), 4);
        o.more_formats = 1u32 << Format::Mp3 as i32;
        assert_eq!(file_count(&song, &o, &[]), 8);
        o.more_formats = 0;
        o.stems = Stems::MixerTracks;
        o.stems_include_master = true;
        let per_section = stem_tracks(&song).len() as i32 + 1;
        assert_eq!(file_count(&song, &o, &[]), 4 * per_section);
        o.sections = false;
        assert_eq!(file_count(&song, &o, &[]), per_section);
    }

    // rea139_midi_export_notes_follow_the_playlist
    #[test]
    fn rea139_midi_export_notes_follow_the_playlist() {
        let mut song = Song::make_default();
        song.patterns.resize(2, Pattern::default());
        song.patterns[0].notes = CowVector::from_vec(vec![
            Note { start: 0, length: 96, key: 60, velocity: 0.8, ..Default::default() },
            Note { start: 384, length: 96, key: 62, velocity: 0.8, ..Default::default() },
            Note { start: 768, length: 96, key: 64, velocity: 0.8, ..Default::default() },
        ]);
        song.patterns[1].notes = CowVector::from_vec(vec![Note { start: 0, length: 2000, key: 48, velocity: 0.8, ..Default::default() }]);
        song.mode = PlayMode::Song;
        song.playlist.clear();
        let a = Clip { pattern: 0, start: 1536, length: 768, ..Default::default() };
        song.playlist.push(a.clone());
        song.playlist.push(Clip { start: 4000, offset: 384, length: 384, ..a.clone() });
        song.playlist.push(Clip { pattern: 1, start: 0, length: 500, ..a.clone() });
        song.playlist.push(Clip { start: 9000, muted: true, ..a });
        let notes = midi_export_notes(&song);
        assert_eq!(notes.len(), 4);
        assert_eq!(notes[0].start, 0);
        assert_eq!(notes[0].key, 48);
        assert_eq!(notes[0].length, 500);
        assert_eq!(notes[1].start, 1536);
        assert_eq!(notes[2].start, 1920);
        assert_eq!(notes[3].start, 4000);
        assert_eq!(notes[3].key, 62);
        song.mode = PlayMode::Pattern;
        song.current_pattern = 0;
        assert_eq!(midi_export_notes(&song).len(), 3);
    }
}
