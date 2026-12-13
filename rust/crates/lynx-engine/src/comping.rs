//! Port of `src/core/Comping.h` / `Comping.cpp`: comping on take lanes.
//!
//! Uses lynx-core's real `Song`, `Clip`, `ClipKind` and `PlaylistTrack`. The C++ calls `noteedit::insertTrack` /
//! `removeTrack`; `NoteEdit.cpp` is not ported to lynx-core yet, so the two small track-list operations are
//! implemented here (documented boundary) exactly as `NoteEdit.cpp` does them.

use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::{Clip, ClipKind, PlaylistTrack, Song, PPQ};

/// A comp group: the comp track and its lanes [first, last].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    pub comp: i32,
    pub first: i32,
    pub last: i32,
}

impl Group {
    pub fn valid(&self) -> bool {
        self.comp >= 0 && self.first == self.comp + 1 && self.last >= self.first
    }
    pub fn is_lane(&self, track: i32) -> bool {
        self.valid() && track >= self.first && track <= self.last
    }
    pub fn lanes(&self) -> i32 {
        if self.valid() { self.last - self.first + 1 } else { 0 }
    }
}

fn is_audio(c: &Clip) -> bool {
    c.kind == ClipKind::Audio && c.length > 0
}

/// The audio clips on `track`, by start.
fn audio_on(song: &Song, track: i32) -> Vec<usize> {
    let mut out: Vec<usize> = (0..song.playlist.size())
        .filter(|&i| song.playlist[i].track == track && is_audio(&song.playlist[i]))
        .collect();
    out.sort_by(|&a, &b| song.playlist[a].start.cmp(&song.playlist[b].start));
    out
}

/// Two clips play the same audio at the same song time (a comp piece and the take it came from).
fn aligned(a: &Clip, b: &Clip) -> bool {
    a.channel == b.channel
        && a.offset - a.start == b.offset - b.start
        && a.offset_fraction == b.offset_fraction
        && a.reversed == b.reversed
        && a.stretch == b.stretch
        && a.pitch == b.pitch
}

fn half_in(c: &Clip) -> i64 {
    if c.fade_curve & 1 != 0 { c.fade_in / 2 } else { 0 }
}
fn half_out(c: &Clip) -> i64 {
    if c.fade_curve & 2 != 0 { c.fade_out / 2 } else { 0 }
}

/// A lane clip of `g` aligned with `c` that holds [from, to); -1: none.
fn lane_clip_holding(song: &Song, g: &Group, c: &Clip, from: i64, to: i64) -> i32 {
    for i in 0..song.playlist.size() {
        let l = &song.playlist[i];
        if g.is_lane(l.track) && is_audio(l) && aligned(l, c) && l.start <= from && l.end() >= to {
            return i as i32;
        }
    }
    -1
}

/// The comp track's audio clips without their uids, by start: what it plays.
fn comp_clips(playlist: &[Clip], comp_track: i32) -> Vec<Clip> {
    let mut out: Vec<Clip> = playlist
        .iter()
        .filter(|c| c.track == comp_track && is_audio(c))
        .cloned()
        .collect();
    for c in &mut out {
        c.uid = 0;
    }
    out.sort_by(|a, b| if a.start != b.start { a.start.cmp(&b.start) } else { a.offset.cmp(&b.offset) });
    out
}

/// Cuts the comp track's audio clips out of [from, to).
fn clear(song: &mut Song, comp_track: i32, from: i64, to: i64) {
    let mut kept: Vec<Clip> = Vec::with_capacity(song.playlist.size() + 1);
    for c in song.playlist.vec() {
        if c.track != comp_track || !is_audio(c) || c.end() <= from || c.start >= to {
            kept.push(c.clone());
            continue;
        }
        if c.start < from {
            let mut head = c.clone();
            head.length = from - c.start;
            head.fade_out = 0;
            head.fade_curve &= !2u8;
            head.fade_in = head.fade_in.min(head.length);
            kept.push(head);
        }
        if c.end() > to {
            let mut tail = c.clone();
            tail.start = to;
            tail.length = c.end() - to;
            tail.offset = c.offset + (to - c.start);
            tail.fade_in = 0;
            tail.fade_curve &= !1u8;
            tail.fade_out = tail.fade_out.min(tail.length);
            tail.uid = 0; // a new clip
            kept.push(tail);
        }
    }
    song.playlist.assign(kept);
}

/// The group `track` belongs to (the comp track or one of its lanes); invalid when the track has no lanes.
pub fn group_of(song: &Song, track: i32) -> Group {
    let count = song.playlist_tracks.len() as i32;
    if track < 0 || track >= count {
        return Group::default();
    }
    let mut header = track;
    while header > 0 && song.playlist_tracks[header as usize].grouped {
        header -= 1;
    }
    if song.playlist_tracks[header as usize].grouped {
        return Group::default();
    }
    let mut g = Group { comp: header, first: header + 1, last: header };
    while g.last + 1 < count && song.playlist_tracks[(g.last + 1) as usize].grouped {
        g.last += 1;
    }
    if g.last < g.first {
        return Group::default();
    }
    g
}

/// Is Playlist track `track` a take lane?
pub fn is_take_lane(song: &Song, track: i32) -> bool {
    if track < 0 || track >= song.playlist_tracks.len() as i32 {
        return false;
    }
    let t = &song.playlist_tracks[track as usize];
    if !t.grouped {
        return false;
    }
    if t.take_lane {
        return true;
    }
    let g = group_of(song, track);
    g.is_lane(track) && song.playlist_tracks[g.comp as usize].comp_track
}

/// `Song::compCrossfadeMs` in ticks at the song's tempo (rounded to an even number: the crossfade is centred).
pub fn crossfade_ticks(song: &Song) -> i64 {
    let ms = (song.comp_crossfade_ms as f64).clamp(0.0, 100.0);
    let ticks = ms / 1000.0 * song.bpm.max(1.0) / 60.0 * PPQ as f64;
    2 * (ticks / 2.0).round() as i64
}

/// The lane clip comp clip `comp_clip` plays a piece of, or -1.
pub fn source_of(song: &Song, g: &Group, comp_clip: i32) -> i32 {
    if !g.valid() || comp_clip < 0 || comp_clip >= song.playlist.size() as i32 {
        return -1;
    }
    let c = &song.playlist[comp_clip as usize];
    if c.track != g.comp || !is_audio(c) {
        return -1;
    }
    lane_clip_holding(song, g, c, c.start + half_in(c), c.end() - half_out(c))
}

/// What the comp takes from each lane: [from, to) per piece.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub lane: i32,
    pub lane_clip: i32,
    pub comp_clip: i32,
    pub from: i64,
    pub to: i64,
}

pub fn used_ranges(song: &Song, g: &Group) -> Vec<Used> {
    let mut out = Vec::new();
    if !g.valid() {
        return out;
    }
    for i in audio_on(song, g.comp) {
        let source = source_of(song, g, i as i32);
        if source >= 0 {
            let c = &song.playlist[i];
            out.push(Used {
                lane: song.playlist[source as usize].track,
                lane_clip: source,
                comp_clip: i as i32,
                from: c.start + half_in(c),
                to: c.end() - half_out(c),
            });
        }
    }
    out
}

/// The comp track's clips without crossfade overlaps: each switch back at the crossfade's centre.
pub fn remove_crossfades(song: &mut Song, comp_track: i32) {
    let order = audio_on(song, comp_track);
    let mut in_done = vec![false; song.playlist.size()];
    let mut out_done = vec![false; song.playlist.size()];
    for k in 1..order.len() {
        let ia = order[k - 1];
        let ib = order[k];
        {
            let a = &song.playlist[ia];
            let b = &song.playlist[ib];
            if (a.fade_curve & 2) == 0 || (b.fade_curve & 1) == 0 || b.start >= a.end() || b.start <= a.start {
                continue;
            }
        }
        let mid = {
            let a = &song.playlist[ia];
            let b = &song.playlist[ib];
            let mid = b.start + (a.end() - b.start) / 2;
            if mid >= b.end() {
                continue;
            }
            mid
        };
        {
            let a = &mut song.playlist[ia];
            a.length = mid - a.start;
            a.fade_out = 0;
            a.fade_curve &= !2u8;
        }
        {
            let b = &mut song.playlist[ib];
            b.offset += mid - b.start;
            b.length -= mid - b.start;
            b.start = mid;
            b.fade_in = 0;
            b.fade_curve &= !1u8;
        }
        out_done[ia] = true;
        in_done[ib] = true;
    }
    // a crossfade whose other side is gone: back to the switch point
    for i in order {
        let c = &mut song.playlist[i];
        if (c.fade_curve & 1) != 0 && !in_done[i] && c.length > c.fade_in / 2 {
            let h = c.fade_in / 2;
            c.start += h;
            c.offset += h;
            c.length -= h;
            c.fade_in = 0;
            c.fade_curve &= !1u8;
        }
        if (c.fade_curve & 2) != 0 && !out_done[i] && c.length > c.fade_out / 2 {
            c.length -= c.fade_out / 2;
            c.fade_out = 0;
            c.fade_curve &= !2u8;
        }
    }
}

/// The comp track's switch points get crossfades of `ticks` (equal power, centred, shortened where a take has no
/// audio beyond the switch). 0 = hard cuts.
pub fn apply_crossfades(song: &mut Song, comp_track: i32, ticks: i64) {
    remove_crossfades(song, comp_track);
    let g = group_of(song, comp_track);
    let order = audio_on(song, comp_track);
    let half = ticks.max(0) / 2;
    for k in 1..order.len() {
        let ia = order[k - 1];
        let ib = order[k];
        if song.playlist[ia].end() != song.playlist[ib].start {
            continue; // not a switch point
        }
        if half == 0 {
            song.playlist[ia].fade_out = 0;
            song.playlist[ib].fade_in = 0;
            continue;
        }
        // how far each take has audio past the switch
        let sa = if g.comp == comp_track { source_of(song, &g, ia as i32) } else { -1 };
        let sb = if g.comp == comp_track { source_of(song, &g, ib as i32) } else { -1 };
        let a = &song.playlist[ia];
        let b = &song.playlist[ib];
        let room_a = if sa >= 0 { song.playlist[sa as usize].end() - a.end() } else { 0 };
        let room_b = if sb >= 0 {
            b.start - song.playlist[sb as usize].start + song.playlist[sb as usize].offset
        } else {
            b.offset
        };
        let length_a = a.length - half_in(a);
        let length_b = b.length;
        let e = half.min(room_a).min(room_b).min(length_a / 2).min(length_b / 2);
        if e <= 0 {
            // no audio to overlap: short linear fades on both sides
            let f = half.min(8).min(length_a / 2).min(length_b / 2);
            song.playlist[ia].fade_out = f.max(0);
            song.playlist[ib].fade_in = f.max(0);
            continue;
        }
        song.playlist[ia].length += e;
        song.playlist[ib].start -= e;
        song.playlist[ib].offset -= e;
        song.playlist[ib].length += e;
        song.playlist[ia].fade_out = 2 * e;
        song.playlist[ib].fade_in = 2 * e;
        song.playlist[ia].fade_curve |= 2;
        song.playlist[ib].fade_curve |= 1;
    }
}

/// The C++ `noteedit::insertTrack` (NoteEdit is not in lynx-core yet).
fn insert_track(song: &mut Song, track: i32) {
    let track = track.max(0);
    for c in song.playlist.edit() {
        if c.track >= track {
            c.track += 1;
        }
    }
    for arrangement in &mut song.arrangements {
        for c in arrangement.clips.edit() {
            if c.track >= track {
                c.track += 1;
            }
        }
    }
    let at = (track as usize).min(song.playlist_tracks.len());
    song.playlist_tracks.insert(at, PlaylistTrack::default());
}

/// The C++ `noteedit::removeTrack` (NoteEdit is not in lynx-core yet).
fn remove_track(song: &mut Song, track: i32) {
    if track < 0 {
        return;
    }
    song.playlist.edit().retain(|c| c.track != track);
    for c in song.playlist.edit() {
        if c.track > track {
            c.track -= 1;
        }
    }
    for arrangement in &mut song.arrangements {
        arrangement.clips.edit().retain(|c| c.track != track);
        for c in arrangement.clips.edit() {
            if c.track > track {
                c.track -= 1;
            }
        }
    }
    if (track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks.remove(track as usize);
    }
}

/// Swipe: [from, to) of take lane `lane` goes to its comp track, replacing what played there.
pub fn swipe(song: &mut Song, lane: i32, from: i64, to: i64) -> bool {
    let g = group_of(song, lane);
    if !g.is_lane(lane) || to <= from {
        return false;
    }
    let before = song.playlist.clone();
    remove_crossfades(song, g.comp);
    clear(song, g.comp, from, to);
    let mut pieces: Vec<Clip> = Vec::new();
    for l in song.playlist.vec() {
        if l.track != lane || !is_audio(l) || l.end() <= from || l.start >= to {
            continue;
        }
        let mut piece = l.clone();
        let s = from.max(l.start);
        let e = to.min(l.end());
        piece.track = g.comp;
        piece.start = s;
        piece.length = e - s;
        piece.offset = l.offset + (s - l.start);
        piece.muted = false;
        piece.fade_in = if s == l.start { l.fade_in.min(piece.length) } else { 0 };
        piece.fade_out = if e == l.end() { l.fade_out.min(piece.length) } else { 0 };
        piece.fade_curve = 0;
        piece.crossfade_in = 0;
        piece.crossfade_out = 0;
        piece.uid = 0;
        pieces.push(piece);
    }
    song.playlist.extend(pieces);
    apply_crossfades(song, g.comp, crossfade_ticks(song));
    if comp_clips(song.playlist.vec(), g.comp) == comp_clips(before.vec(), g.comp) {
        song.playlist = before;
        return false;
    }
    true
}

/// Swipe of one lane clip only (the clip's range ∩ [from, to)).
pub fn swipe_clip(song: &mut Song, clip_index: i32, from: i64, to: i64) -> bool {
    if clip_index < 0 || clip_index >= song.playlist.size() as i32 {
        return false;
    }
    let l = &song.playlist[clip_index as usize];
    if !is_audio(l) {
        return false;
    }
    let (track, start, end) = (l.track, l.start, l.end());
    swipe(song, track, from.max(start), to.min(end))
}

/// `lane` plays instead of its comp track; -1: off. Only one lane at a time.
pub fn set_audition(song: &mut Song, lane: i32) {
    let g = group_of(song, lane);
    if !g.is_lane(lane) {
        song.audition_lane = -1;
        song.audition_comp = -1;
        return;
    }
    song.audition_lane = lane;
    song.audition_comp = g.comp;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuditionedTrack {
    pub lane: i32,
    pub name: String,
}

pub fn auditioned_track(song: &Song) -> AuditionedTrack {
    if song.audition_lane < 0 || song.audition_lane >= song.playlist_tracks.len() as i32 {
        return AuditionedTrack::default();
    }
    AuditionedTrack {
        lane: song.audition_lane,
        name: song.playlist_tracks[song.audition_lane as usize].name.clone(),
    }
}

/// An edit that moves rows ends the audition.
pub fn check_audition(song: &mut Song, before: &AuditionedTrack) {
    if before.lane < 0 || song.audition_lane != before.lane {
        return;
    }
    let g = group_of(song, before.lane);
    if !g.is_lane(before.lane) || g.comp != song.audition_comp || song.playlist_tracks[before.lane as usize].name != before.name {
        set_audition(song, -1);
    }
}

/// The song's time selection goes to the comp (a swipe).
pub fn swipe_selection(song: &mut Song, lane: i32) -> bool {
    let g = group_of(song, lane);
    if !g.is_lane(lane) || !is_comp(song, g.comp) || song.loop_end <= song.loop_start || song.loop_start < 0 {
        return false;
    }
    swipe(song, lane, song.loop_start, song.loop_end)
}

/// Flatten: the comp track's clips stay, the lanes (and their clips) are removed.
pub fn flatten(song: &mut Song, comp_track: i32) -> bool {
    let g = group_of(song, comp_track);
    if !g.valid() || g.comp != comp_track {
        return false;
    }
    let mut t = g.last;
    while t >= g.first {
        remove_track(song, t);
        t -= 1;
    }
    if (comp_track as usize) < song.playlist_tracks.len() {
        song.playlist_tracks[comp_track as usize].collapsed = false;
        song.playlist_tracks[comp_track as usize].comp_track = false;
    }
    set_audition(song, -1);
    true
}

/// Whether `track` heads a comp.
pub fn is_comp(song: &Song, track: i32) -> bool {
    let g = group_of(song, track);
    g.valid() && g.comp == track && song.playlist_tracks[track as usize].comp_track
}

/// Whether "Comp these takes" can run on the group of `track`.
pub fn can_comp(song: &Song, track: i32) -> bool {
    let g = group_of(song, track);
    if !g.valid() || is_comp(song, g.comp) {
        return false;
    }
    song.playlist.iter().any(|c| c.track >= g.comp && c.track <= g.last && is_audio(c))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SwipeStyle {
    QuickSwipe,
    LiveSelectEnter,
    Both,
}
pub const SWIPE_STYLE: SwipeStyle = SwipeStyle::Both;

pub fn drag_swipes(style: SwipeStyle, draw_tool: bool) -> bool {
    style != SwipeStyle::LiveSelectEnter || draw_tool
}
pub fn selection_swipes(style: SwipeStyle) -> bool {
    style != SwipeStyle::QuickSwipe
}

/// "Comp these takes": one new comp track right above the group; returns the comp track (-1: see can_comp).
pub fn comp_takes(song: &mut Song, track: i32) -> i32 {
    if !can_comp(song, track) {
        return -1;
    }
    let g = group_of(song, track);

    // the recording order of the rows: by each row's latest clip
    let mut rows: Vec<((i32, i64), i32)> = Vec::new();
    for t in g.comp..=g.last {
        let clips = audio_on(song, t);
        if clips.is_empty() {
            continue;
        }
        let mut key = (-1i32, 0i64);
        for i in clips {
            let c = &song.playlist[i];
            key = key.max((c.channel, c.offset - c.start));
        }
        rows.push((key, t));
    }
    if rows.is_empty() {
        return -1;
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    // the names: the header's when it has one, else "Track N"
    let mut base = song.playlist_tracks[g.comp as usize].name.clone();
    if base.is_empty() {
        base = format!("Track {}", g.comp + 1);
    }
    insert_track(song, g.comp);
    {
        let comp = &mut song.playlist_tracks[g.comp as usize];
        comp.comp_track = true;
        comp.name = format!("{base} comp");
    }
    let mut t = g.comp + 1;
    while t <= g.last + 1 {
        let lane = &mut song.playlist_tracks[t as usize];
        lane.grouped = true;
        lane.collapsed = false;
        if lane.mode == PlaylistTrackMode::Audio {
            lane.mode = PlaylistTrackMode::Unassigned;
            lane.mixer_track = -1;
        }
        t += 1;
    }
    for (k, &(_, row)) in rows.iter().enumerate() {
        let lane = &mut song.playlist_tracks[(row + 1) as usize];
        if lane.name.is_empty() || lane.name == base {
            lane.name = format!("{base} (take {})", k + 1);
        }
    }
    for c in song.playlist.edit() {
        if c.track > g.comp && c.track <= g.last + 1 && is_audio(c) {
            c.muted = true;
        }
    }
    set_audition(song, -1);

    let last = rows.last().unwrap().1 + 1;
    let mut from = -1i64;
    let mut to = 0i64;
    for i in audio_on(song, last) {
        let c = &song.playlist[i];
        from = if from < 0 { c.start } else { from.min(c.start) };
        to = to.max(c.end());
    }
    swipe(song, last, from, to);
    g.comp
}
