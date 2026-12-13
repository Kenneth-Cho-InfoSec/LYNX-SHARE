//! Port of `src/core/PlaylistTrackOps.{h,cpp}`: FL's Playlist track tools (Lock to content / to this size, Auto name,
//! Send pattern instances here, the Tools macros, Merge pattern clips, Clone tracks, "Create variants"). Plain edits on
//! a `Song`, each one undo step in the host. Tests from `tests/Playlist168fTests.inc`.
//!
//! Ported here: the lock / size / naming / send / reset / group / purge tools, the merge candidates and pattern-clip
//! merge, the track clone and the stretch with / without variants. The automation merges (`mergeAutomationClips`,
//! `checkAutomationMerge`, the lossy samples) are not ported yet.

use std::collections::BTreeMap;

use lynx_core::song::links::PlaylistTrackMode;
use lynx_core::song::noteedit;
use lynx_core::song::playlistops::trackmodes;
use lynx_core::song::rackops;
use lynx_core::cowvector::CowVector;
use lynx_core::song::eventedit;
use lynx_core::song::pattern::Pattern;
use lynx_core::song::{
    Automation, AutomationPoint, Clip, ClipKind, InstrumentKind, PatternEvent, PatternEvents, PlaylistTrack, Song,
};

const FL_LOCK_ICON: i32 = 93;

fn track_at(song: &mut Song, track: i32) -> &mut PlaylistTrack {
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
    }
    &mut song.playlist_tracks[track as usize]
}

fn find_track(song: &Song, track: i32) -> Option<&PlaylistTrack> {
    if track >= 0 { song.playlist_tracks.get(track as usize) } else { None }
}

fn source_of(c: &Clip) -> i32 {
    match c.kind {
        ClipKind::Pattern => c.pattern,
        ClipKind::Audio => c.channel,
        ClipKind::Automation => c.automation,
    }
}

fn same_source(a: &Clip, b: &Clip) -> bool {
    a.kind == b.kind && source_of(a) == source_of(b)
}

fn any_clip_on(song: &Song, track: i32) -> bool {
    song.playlist.iter().any(|c| c.track == track)
        || song
            .arrangements
            .iter()
            .enumerate()
            .any(|(i, a)| i as i32 != song.current_arrangement && a.clips.iter().any(|c| c.track == track))
}

fn set_lock_icon(track: &mut PlaylistTrack, on: bool) {
    if on && track.icon == 0 {
        track.icon = FL_LOCK_ICON;
    } else if !on && track.icon == FL_LOCK_ICON {
        track.icon = 0;
    }
}

/// The clip the track holds most: the clips of `track` counted by their template (kind, source, length, offset) and
/// the first clip of the most frequent one; -1 when the track is empty.
pub fn dominant_clip(song: &Song, track: i32) -> i32 {
    let mut counts: BTreeMap<(i32, i32, i64, i64), (i32, i32)> = BTreeMap::new();
    let (mut best, mut best_count) = (-1, 0);
    for (i, c) in song.playlist.iter().enumerate() {
        if c.track != track {
            continue;
        }
        let entry = counts.entry((c.kind as i32, source_of(c), c.length, c.offset)).or_insert((0, i as i32));
        entry.0 += 1;
        if entry.0 > best_count {
            best_count = entry.0;
            best = entry.1;
        }
    }
    best
}

/// FL's auto name: the track takes the name and colour of the source most of its clips play; an empty track gets an
/// empty name and the default colour.
pub fn auto_name(song: &mut Song, track: i32) {
    if track < 0 {
        return;
    }
    let mut counts: BTreeMap<(i32, i32), i32> = BTreeMap::new();
    let (mut best, mut best_count) = ((-1, -1), 0);
    for c in song.playlist.iter() {
        if c.track != track {
            continue;
        }
        let key = (c.kind as i32, source_of(c));
        let count = counts.entry(key).or_insert(0);
        *count += 1;
        if *count > best_count {
            best = key;
            best_count = *count;
        }
    }
    let mut name = String::new();
    let mut colour = 0;
    let source = best.1;
    if best_count > 0 && best.0 == ClipKind::Pattern as i32 && source >= 0 && (source as usize) < song.patterns.len() {
        name = song.patterns[source as usize].name.clone();
        colour = song.patterns[source as usize].colour;
    } else if best_count > 0 && best.0 == ClipKind::Audio as i32 && source >= 0 && (source as usize) < song.channels.size() {
        name = song.channels[source as usize].name.clone();
        colour = song.channels[source as usize].colour;
    } else if best_count > 0 && best.0 == ClipKind::Automation as i32 && source >= 0 && (source as usize) < song.automations.size() {
        name = song.automations[source as usize].name.clone();
    }
    let t = track_at(song, track);
    t.name = name;
    t.colour = colour;
}

/// "Lock to content" on / off for `tracks` (the menu's track first: the others follow its new state). Turning it on
/// names a track that has no name yet.
pub fn toggle_lock_to_content(song: &mut Song, tracks: &[i32]) {
    let Some(&first_index) = tracks.first() else { return };
    if first_index < 0 {
        return;
    }
    let on = !find_track(song, first_index).map(|t| t.locked_to_content).unwrap_or(false);
    for &t in tracks {
        if t < 0 {
            continue;
        }
        let track = track_at(song, t);
        track.locked_to_content = on;
        set_lock_icon(track, on);
        if on && song.playlist_tracks[t as usize].name.is_empty() {
            auto_name(song, t);
        }
    }
}

/// A clip about to be painted on a locked track: when the track already holds clips and none of them plays the clip's
/// source, the clip becomes a copy of the track's dominant clip at the click. Returns true when it changed the clip.
pub fn apply_lock_to_content(song: &Song, clip: &mut Clip) -> bool {
    let Some(t) = find_track(song, clip.track) else { return false };
    if !t.locked_to_content || t.mode == PlaylistTrackMode::Instrument {
        return false;
    }
    for c in song.playlist.iter() {
        if c.track == clip.track && same_source(c, clip) {
            return false;
        }
    }
    let dominant = dominant_clip(song, clip.track);
    if dominant < 0 {
        return false;
    }
    let mut copy = song.playlist[dominant as usize].clone();
    copy.start = clip.start;
    copy.track = clip.track;
    copy.muted = false;
    *clip = copy;
    true
}

/// Tools › "Lock all playlist tracks to content" / "Unlock all": tracks 0…count−1. `resize` = the "Also resize…" Yes:
/// locking sets every row to the minimum height, unlocking back to 100 %.
pub fn lock_all(song: &mut Song, count: i32, lock: bool, resize: bool) {
    for t in 0..count {
        let track = track_at(song, t);
        track.locked_to_content = lock;
        set_lock_icon(track, lock);
        if lock && track.name.is_empty() {
            auto_name(song, t);
        }
        if resize {
            let again = track_at(song, t);
            again.locked_height = if lock { 1 } else { -1 };
            again.height = 0;
        }
    }
}

pub fn is_size_locked(song: &Song, track: i32) -> bool {
    find_track(song, track).map(|t| t.locked_height > 0).unwrap_or(false)
}

/// Locks the tracks at `shown_height` px, or unlocks them (keeps −height); the other selected tracks copy the first.
pub fn toggle_size_lock(song: &mut Song, tracks: &[i32], shown_height: i32) {
    let Some(&first_index) = tracks.first() else { return };
    if first_index < 0 {
        return;
    }
    let first = track_at(song, first_index);
    first.locked_height = if first.locked_height < 1 { shown_height.max(1) } else { -first.locked_height };
    let value = first.locked_height;
    for &t in tracks {
        if t >= 0 {
            track_at(song, t).locked_height = value;
        }
    }
}

/// The Size menu sets a size and unlocks the track.
pub fn unlock_size(track: &mut PlaylistTrack) {
    track.locked_height = -track.locked_height.abs();
    if track.locked_height == 0 {
        track.locked_height = -1;
    }
}

/// The selected pattern clips move to `track`; without a selection every clip of the current pattern does. Positions
/// stay; a track without a name is auto-named afterwards. Returns how many clips moved.
pub fn send_pattern_instances_here(song: &mut Song, track: i32, selection: &[i32]) -> i32 {
    if track < 0 {
        return 0;
    }
    let mut moved = 0;
    let mut move_clip = |c: &mut Clip| {
        if c.kind == ClipKind::Pattern && c.track != track {
            c.track = track;
            moved += 1;
        }
    };
    if !selection.is_empty() {
        for &i in selection {
            if i >= 0 && (i as usize) < song.playlist.size() {
                move_clip(&mut song.playlist.edit()[i as usize]);
            }
        }
    } else {
        let current = song.current_pattern;
        for c in song.playlist.edit() {
            if c.kind == ClipKind::Pattern && c.pattern == current {
                move_clip(c);
            }
        }
    }
    if find_track(song, track).is_none() || song.playlist_tracks[track as usize].name.is_empty() {
        auto_name(song, track);
    }
    moved
}

/// "Reset empty playlist tracks": a track without clips whose mode is unassigned and that has a name, a colour (or a
/// lock) goes back to the defaults. Returns how many were reset.
pub fn reset_empty_tracks(song: &mut Song) -> i32 {
    let mut reset = 0;
    for t in (0..song.playlist_tracks.len() as i32).rev() {
        let track = &song.playlist_tracks[t as usize];
        if any_clip_on(song, t) || track.mode != PlaylistTrackMode::Unassigned {
            continue;
        }
        if track.name.is_empty() && track.colour == 0 && track.icon == 0 && !track.locked_to_content {
            continue;
        }
        song.playlist_tracks[t as usize] = PlaylistTrack::default();
        reset += 1;
    }
    reset
}

/// "Collapse all grouped tracks" / "Expand all grouped tracks": every group header.
pub fn set_all_groups_collapsed(song: &mut Song, collapsed: bool) {
    for t in 0..song.playlist_tracks.len() as i32 {
        if noteedit::is_group_header(song, t) {
            song.playlist_tracks[t as usize].collapsed = collapsed;
        }
    }
}

/// The audio clip channels nothing uses: no clip in any arrangement and no note in any pattern plays them.
pub fn unused_audio_clip_channels(song: &Song) -> Vec<i32> {
    let mut used = vec![false; song.channels.size()];
    let mut mark = |clips: &[Clip]| {
        for c in clips {
            if c.kind == ClipKind::Audio && c.channel >= 0 && (c.channel as usize) < used.len() {
                used[c.channel as usize] = true;
            }
        }
    };
    mark(song.playlist.as_slice());
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            mark(a.clips.as_slice());
        }
    }
    if let Some(grid) = &song.clip_grid {
        mark(&grid.clips);
    }
    for p in &song.patterns {
        for n in p.notes.iter() {
            if n.channel >= 0 && (n.channel as usize) < used.len() {
                used[n.channel as usize] = true;
            }
        }
    }
    (0..song.channels.size() as i32)
        .filter(|&c| !used[c as usize] && song.channels[c as usize].instrument == InstrumentKind::AudioClip)
        .collect()
}

pub fn purge_unused_audio_clips(song: &mut Song) -> i32 {
    rackops::remove_channels(song, unused_audio_clip_channels(song))
}

/// Which clips Ctrl+G merges: the selected ones, or every clip when nothing is selected.
pub fn merge_candidates(song: &Song, selection: &[i32]) -> Vec<i32> {
    if selection.is_empty() {
        return (0..song.playlist.size() as i32).collect();
    }
    selection.iter().copied().filter(|&i| i >= 0 && (i as usize) < song.playlist.size()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeResult {
    Merged,
    NotEnough,
    MixedKinds,
}

/// FL's unique track name: `base`, else "base 2", "base 3"… the first no other track has.
pub fn unique_track_name(song: &Song, base: &str, except: i32) -> String {
    let taken = |name: &str| {
        song.playlist_tracks.iter().enumerate().any(|(t, track)| t as i32 != except && track.name == name)
    };
    if !taken(base) {
        return base.to_string();
    }
    let mut n = 2;
    loop {
        let name = format!("{base} {n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

/// The tracks to clone: `selected` grown by the members of the groups whose header is selected when `grouped_tracks`.
pub fn tracks_to_clone(song: &Song, mut selected: Vec<i32>, grouped_tracks: bool) -> Vec<i32> {
    if grouped_tracks {
        let chosen = selected.clone();
        for t in chosen {
            if noteedit::is_group_header(song, t) {
                selected.extend(noteedit::group_members(song, t));
            }
        }
    }
    selected.sort();
    selected.dedup();
    selected.retain(|&t| t >= 0);
    selected
}

/// How many clips (all arrangements) play audio channel `channel`.
pub fn clips_of_channel(song: &Song, channel: i32) -> i32 {
    let mut count = song.playlist.iter().filter(|c| c.kind == ClipKind::Audio && c.channel == channel).count();
    for (i, a) in song.arrangements.iter().enumerate() {
        if i as i32 != song.current_arrangement {
            count += a.clips.iter().filter(|c| c.kind == ClipKind::Audio && c.channel == channel).count();
        }
    }
    count as i32
}

/// The clip already has its own settings (pitch, stretch, reverse).
pub fn is_variant(clip: &Clip) -> bool {
    clip.pitch != 0.0 || clip.stretch != 1.0 || clip.reversed
}

/// Stretching audio clip `index` from `original` (its state when the drag started) to `new_length` (and `new_start`):
/// with Create variants on and another clip on the same channel (or when the clip is already a variant) only this clip
/// changes (its own stretch); otherwise the channel's timing changes, so every clip of the channel follows. `before`
/// is the clip list when the drag started.
pub fn stretch_audio_clip(song: &mut Song, before: &[Clip], index: i32, new_start: i64, new_length: i64, create_variants: bool) {
    if index < 0 || index as usize >= before.len() || index as usize >= song.playlist.size() || before[index as usize].kind != ClipKind::Audio {
        return;
    }
    let original = before[index as usize].clone();
    let new_length = new_length.max(1);
    let ratio = new_length as f64 / original.length.max(1) as f64;
    let same_channel = before.iter().filter(|c| c.kind == ClipKind::Audio && c.channel == original.channel).count();
    let variant = (create_variants && same_channel >= 2) || is_variant(&original);
    let count = before.len().min(song.playlist.size());
    for i in 0..count {
        let from = before[i].clone();
        if i as i32 != index && (variant || from.kind != ClipKind::Audio || from.channel != original.channel) {
            continue;
        }
        let c = &mut song.playlist.edit()[i];
        if i as i32 == index {
            c.start = new_start.max(0);
            c.length = new_length;
        } else {
            c.start = from.start;
            c.length = ((from.length as f64 * ratio).round() as i64).max(1);
        }
        c.stretch = (from.stretch * ratio).clamp(0.01, 100.0);
        let offset = (from.offset as f64 + from.offset_fraction as f64) * ratio;
        c.offset = offset.floor() as i64;
        c.offset_fraction = (offset - c.offset as f64) as f32;
        c.fade_in = from.fade_in.min(c.length);
        c.fade_out = from.fade_out.min(c.length - c.fade_in);
    }
}

/// FL's "Auto name clips" (round 190mp): every source the track's clips play, in the order the clips start, takes the
/// track's name (the first plain, the next "Name #2"…) and colour (patterns, channels; the track's icon too). A leading
/// "-" of the track name is dropped. Returns how many sources were named.
pub fn auto_name_clips(song: &mut Song, track: i32) -> i32 {
    if track < 0 || track as usize >= song.playlist_tracks.len() {
        return 0;
    }
    let info = song.playlist_tracks[track as usize].clone();
    let name = info.name.strip_prefix('-').unwrap_or(&info.name).to_string();
    if name.is_empty() {
        return 0;
    }
    let mut clips: Vec<usize> = (0..song.playlist.size()).filter(|&i| song.playlist[i].track == track).collect();
    clips.sort_by_key(|&i| song.playlist[i].start); // stable
    let mut seen: Vec<(ClipKind, i32)> = Vec::new();
    let mut named = 0;
    for i in clips {
        let (kind, source) = {
            let c = &song.playlist[i];
            (c.kind, source_of(c))
        };
        let key = (kind, source);
        if source < 0 || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let label = if named == 0 { name.clone() } else { format!("{name} #{}", named + 1) };
        match kind {
            ClipKind::Pattern if (source as usize) < song.patterns.len() => {
                let p = &mut song.patterns[source as usize];
                p.name = label;
                if info.colour != 0 {
                    p.colour = info.colour;
                }
            }
            ClipKind::Audio if (source as usize) < song.channels.size() => {
                let ch = &mut song.channels.edit()[source as usize];
                ch.name = label;
                if info.colour != 0 {
                    ch.colour = info.colour;
                }
                if info.icon > 0 {
                    ch.icon = info.icon;
                }
            }
            ClipKind::Automation if (source as usize) < song.automations.size() => {
                song.automations.edit()[source as usize].name = label;
            }
            _ => continue,
        }
        named += 1;
    }
    named
}

fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    let mut n = 2;
    loop {
        let name = format!("{base} #{n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

/// Every clip of `clips` must be a pattern clip and at least two of them must be unmuted; the content each clip shows
/// goes into a new pattern after the lowest pattern involved, and one clip of it replaces them at the first clip's
/// start on the topmost of their tracks. Returns the result and the new clip's index (-1 when not merged).
pub fn merge_pattern_clips(song: &mut Song, clips: &[i32]) -> (MergeResult, i32) {
    let mut list: Vec<usize> = clips.iter().filter(|&&i| i >= 0 && (i as usize) < song.playlist.size()).map(|&i| i as usize).collect();
    list.sort_unstable();
    list.dedup();
    if list.iter().any(|&i| song.playlist[i].kind != ClipKind::Pattern) {
        return (MergeResult::MixedKinds, -1);
    }
    list.retain(|&i| !song.playlist[i].muted);
    if list.len() < 2 {
        return (MergeResult::NotEnough, -1);
    }
    list.sort_by(|&a, &b| {
        let x = &song.playlist[a];
        let y = &song.playlist[b];
        x.start.cmp(&y.start).then(x.track.cmp(&y.track))
    });
    let first = song.playlist[list[0]].clone();
    let mut lowest = song.patterns.len() as i32;
    let mut end = first.end();
    let mut top_track = first.track;
    for &i in &list {
        let c = &song.playlist[i];
        lowest = lowest.min(c.pattern);
        end = end.max(c.end());
        top_track = top_track.min(c.track);
    }

    // the content: what each clip shows of its pattern, repeated along a clip longer than it
    let meter = song.meter();
    let mut merged = Pattern::default();
    for &i in &list {
        let c = song.playlist[i].clone();
        if c.pattern < 0 || (c.pattern as usize) >= song.patterns.len() {
            continue;
        }
        let p = &song.patterns[c.pattern as usize];
        let period = p.effective_length(meter).max(1);
        let (from, to) = (c.offset, c.offset + c.length);
        let shift = c.start - first.start - c.offset;
        let mut base = (from / period) * period;
        while base < to {
            for n in p.notes.iter() {
                let at = base + n.start;
                if at >= from && at < to {
                    let mut n = n.clone();
                    n.start = at + shift;
                    merged.notes.push(n);
                }
            }
            for lane in &p.events {
                let at_lane = match merged.events.iter().position(|l| l.target == lane.target) {
                    Some(x) => x,
                    None => {
                        merged.events.push(PatternEvents { target: lane.target, events: Vec::new() });
                        merged.events.len() - 1
                    }
                };
                for e in &lane.events {
                    let at = base + e.tick;
                    if at >= from && at < to {
                        let mut e = *e;
                        e.tick = at + shift;
                        merged.events[at_lane].events.push(e);
                    }
                }
            }
            base += period;
        }
    }
    merged.sort_notes();
    for lane in &mut merged.events {
        lane.events.sort_by_key(|e| e.tick); // stable
        lane.events.dedup_by_key(|e| e.tick);
    }
    let source = &song.patterns[first.pattern.clamp(0, song.patterns.len() as i32 - 1) as usize];
    merged.colour = source.colour;
    merged.name = free_name(&source.name, |n| song.patterns.iter().any(|p| p.name == n)) + " (merged)";

    let mut doomed = list.clone();
    doomed.sort_unstable_by(|a, b| b.cmp(a));
    for i in doomed {
        song.playlist.remove(i);
    }
    let name = merged.name.clone();
    let index = rackops::insert_pattern(song, (lowest + 1).min(song.patterns.len() as i32), &name);
    song.patterns[index as usize] = merged;
    song.patterns[index as usize].name = name;
    song.current_pattern = index;

    let clip = Clip { kind: ClipKind::Pattern, pattern: index, track: top_track, start: first.start, length: (end - first.start).max(1), ..Default::default() };
    song.playlist.push(clip);
    (MergeResult::Merged, song.playlist.size() as i32 - 1)
}

/// Like [`merge_pattern_clips`], then every other group of clips with the same content at the same relative times
/// becomes one more clip of the new pattern. Returns the result, the new clip and how many similar groups.
pub fn merge_similar_pattern_clips(song: &mut Song, clips: &[i32]) -> (MergeResult, i32, i32) {
    let mut list: Vec<usize> = clips
        .iter()
        .filter(|&&i| i >= 0 && (i as usize) < song.playlist.size() && song.playlist[i as usize].kind == ClipKind::Pattern && !song.playlist[i as usize].muted)
        .map(|&i| i as usize)
        .collect();
    list.sort_unstable();
    list.dedup();
    if list.len() < 2 {
        return (MergeResult::NotEnough, -1, 0);
    }

    #[derive(Clone)]
    struct Wanted {
        pattern: i32,
        start: i64,
        offset: i64,
        length: i64,
        found: bool,
    }
    let mut group: Vec<Wanted> = list
        .iter()
        .map(|&i| {
            let c = &song.playlist[i];
            Wanted { pattern: c.pattern, start: c.start, offset: c.offset, length: c.length, found: false }
        })
        .collect();
    group.sort_by_key(|w| w.start); // stable

    let indexes: Vec<i32> = list.iter().map(|&i| i as i32).collect();
    let (result, added) = merge_pattern_clips(song, &indexes);
    if result != MergeResult::Merged {
        return (result, added, 0);
    }
    let merged = song.playlist[added as usize].clone();
    for w in &mut group {
        if w.pattern >= merged.pattern {
            w.pattern += 1;
        }
    }
    let same = |w: &Wanted, c: &Clip| c.kind == ClipKind::Pattern && !c.muted && c.pattern == w.pattern && c.offset == w.offset && c.length == w.length;

    let mut similar = 0;
    loop {
        let mut again = false;
        let mut order: Vec<usize> = (0..song.playlist.size()).collect();
        order.sort_by_key(|&i| song.playlist[i].start);
        for &anchor_index in &order {
            let anchor = song.playlist[anchor_index].clone();
            if !same(&group[0], &anchor) {
                continue;
            }
            for w in &mut group {
                w.found = false;
            }
            let mut hits = Vec::new();
            let mut top_track = anchor.track;
            let mut found: usize = 0;
            let shift = group[0].start - anchor.start;
            let group_len = group.len();
            for &i in &order {
                let c = &song.playlist[i];
                if c.start < anchor.start {
                    continue;
                }
                for w in &mut group {
                    if !w.found && w.start == c.start + shift && same(w, c) {
                        w.found = true;
                        found += 1;
                        hits.push(i);
                        top_track = top_track.min(c.track);
                        if found >= group_len {
                            break;
                        }
                    }
                }
            }
            if found < group.len() {
                continue;
            }
            hits.sort_unstable();
            hits.dedup();
            for &h in hits.iter().rev() {
                song.playlist.remove(h);
            }
            let mut instance = merged.clone();
            instance.uid = 0;
            instance.start = anchor.start;
            instance.track = top_track;
            song.playlist.push(instance);
            similar += 1;
            again = true;
            break;
        }
        if !again {
            break;
        }
    }
    (MergeResult::Merged, added, similar)
}

fn automation_clips_in_order(song: &Song, clips: &[i32]) -> Vec<Clip> {
    let mut list = Vec::new();
    for &i in clips {
        if i < 0 || (i as usize) >= song.playlist.size() {
            continue;
        }
        let c = &song.playlist[i as usize];
        if c.kind != ClipKind::Automation || c.automation < 0 || (c.automation as usize) >= song.automations.size() || song.automations[c.automation as usize].is_live() {
            return Vec::new();
        }
        list.push(c.clone());
    }
    list.sort_by_key(|c| c.start); // stable
    list
}

fn shows_whole_automation(c: &Clip, a: &Automation) -> bool {
    c.offset == 0 && c.length >= a.length()
}

fn has_control_points_at_ends(c: &Clip, a: &Automation) -> bool {
    if shows_whole_automation(c, a) {
        return true;
    }
    let has = |tick: i64| a.points.iter().any(|p| p.tick == tick);
    has(c.offset) && has(c.offset + c.length)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationMergeCheck {
    Ok,
    TooFew,
    NotAutomation,
    MissingEnds,
    Overlapping,
}

/// In FL's order of checks: at least two clips, only plain automation clips, control points at every window's ends,
/// no overlap.
pub fn check_automation_merge(song: &Song, clips: &[i32]) -> AutomationMergeCheck {
    if clips.len() < 2 {
        return AutomationMergeCheck::TooFew;
    }
    let list = automation_clips_in_order(song, clips);
    if list.len() < 2 {
        return AutomationMergeCheck::NotAutomation;
    }
    for c in &list {
        if !has_control_points_at_ends(c, &song.automations[c.automation as usize]) {
            return AutomationMergeCheck::MissingEnds;
        }
    }
    for pair in list.windows(2) {
        if pair[1].start < pair[0].end() {
            return AutomationMergeCheck::Overlapping;
        }
    }
    AutomationMergeCheck::Ok
}

/// FL's "Target links conflict": the clips don't all drive the same parameter.
pub fn automation_links_conflict(song: &Song, clips: &[i32]) -> bool {
    let list = automation_clips_in_order(song, clips);
    list.windows(2).any(|p| song.automations[p[1].automation as usize].target != song.automations[p[0].automation as usize].target)
}

fn cut_overlaps(list: &mut [Clip]) {
    for i in 0..list.len().saturating_sub(1) {
        list[i].length = list[i].length.min(list[i + 1].start - list[i].start);
    }
}

/// The sampled curve of the merged clips (later clips cut off overlapping ones), before it goes through the
/// events-to-automation tool.
pub fn automation_merge_samples(song: &Song, clips: &[i32]) -> PatternEvents {
    let mut samples = PatternEvents::default();
    let mut list = automation_clips_in_order(song, clips);
    if list.len() < 2 {
        return samples;
    }
    cut_overlaps(&mut list);
    let origin = list[0].start;
    for (i, c) in list.iter().enumerate() {
        let a = &song.automations[c.automation as usize];
        let at = c.start - origin;
        if let Some(last) = samples.events.last() {
            if last.tick < at - 1 {
                samples.events.push(PatternEvent { tick: at - 1, value: last.value });
            }
        }
        let last = if i + 1 == list.len() { c.length } else { c.length - 1 };
        for t in 0..=last {
            samples.events.push(PatternEvent { tick: at + t, value: a.value_at((c.offset + t) as f64) });
        }
    }
    samples
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutomationLinks {
    KeepFirst,
    MergeAll,
    DeleteAll,
}

fn replace_with_merged_automation(song: &mut Song, clips: &[i32], list: &[Clip], merged: Automation, links: AutomationLinks) -> i32 {
    let first = list[0].clone();
    let origin = first.start;
    let source = song.automations[first.automation as usize].clone();
    let mut merged = merged;
    merged.name = free_name(&format!("{} - merged", source.name), |n| song.automations.iter().any(|a| a.name == n));
    if links != AutomationLinks::DeleteAll {
        merged.target = source.target;
    }
    let mut other_targets = Vec::new();
    if links == AutomationLinks::MergeAll {
        for c in list {
            let t = song.automations[c.automation as usize].target;
            if t != merged.target && !other_targets.contains(&t) {
                other_targets.push(t);
            }
        }
    }
    let mut end = origin;
    for c in list {
        end = end.max(c.end());
    }
    let mut doomed: Vec<usize> = clips.iter().filter(|&&i| i >= 0 && (i as usize) < song.playlist.size()).map(|&i| i as usize).collect();
    doomed.sort_unstable();
    doomed.dedup();
    for &i in doomed.iter().rev() {
        song.playlist.remove(i);
    }
    let add_clip = |song: &mut Song, a: Automation| -> i32 {
        song.automations.push(a);
        let c = Clip {
            kind: ClipKind::Automation,
            automation: song.automations.size() as i32 - 1,
            track: first.track,
            start: origin,
            length: (end - origin).max(1),
            ..Default::default()
        };
        song.playlist.push(c);
        song.playlist.size() as i32 - 1
    };
    let result = add_clip(song, merged.clone());
    for target in other_targets {
        let mut extra = merged.clone();
        extra.target = target;
        extra.name = free_name(&merged.name, |n| song.automations.iter().any(|a| a.name == n));
        add_clip(song, extra);
    }
    result
}

/// A new automation holding what each clip shows, one clip of it at the first clip's place; the old clips go, their
/// automations stay. Returns the new clip's index, or -1.
pub fn merge_automation_clips(song: &mut Song, clips: &[i32], links: AutomationLinks) -> i32 {
    let list = automation_clips_in_order(song, clips);
    if list.len() < 2 {
        return -1;
    }
    let origin = list[0].start;
    let mut merged = Automation::default();
    for (i, c) in list.iter().enumerate() {
        let a = &song.automations[c.automation as usize];
        let at = c.start - origin;
        if i > 0 {
            if let Some(last) = merged.points.edit().last_mut() {
                last.tension = 0.0;
                last.mode = 0;
                let value = last.value;
                if list[i - 1].end() < c.start {
                    merged.points.push(AutomationPoint { tick: at, value, ..Default::default() });
                }
            }
        }
        let whole = shows_whole_automation(c, a);
        for p in a.points.iter() {
            if whole || (p.tick >= c.offset && p.tick <= c.offset + c.length) {
                let mut p = p.clone();
                p.tick += at - c.offset;
                merged.points.push(p);
            }
        }
    }
    replace_with_merged_automation(song, clips, &list, merged, links)
}

/// The lossy merge: each clip's curve is sampled, later clips cutting off overlapping ones; the samples go through the
/// events-to-automation tool at `sensitivity`.
pub fn merge_automation_clips_lossy(song: &mut Song, clips: &[i32], links: AutomationLinks, sensitivity: f32) -> i32 {
    let mut list = automation_clips_in_order(song, clips);
    if list.len() < 2 {
        return -1;
    }
    let samples = automation_merge_samples(song, clips);
    let mut merged = Automation::default();
    merged.points = CowVector::from_vec(eventedit::to_automation_points(&samples, sensitivity));
    cut_overlaps(&mut list);
    replace_with_merged_automation(song, clips, &list, merged, links)
}

/// Inserts a track header at `track` and moves the clips at or below it down (every arrangement).
fn insert_track(song: &mut Song, track: i32) {
    let track = track.max(0) as usize;
    for c in song.playlist.edit() {
        if c.track >= track as i32 {
            c.track += 1;
        }
    }
    for i in 0..song.arrangements.len() {
        if i as i32 != song.current_arrangement {
            for c in song.arrangements[i].clips.edit() {
                if c.track >= track as i32 {
                    c.track += 1;
                }
            }
        }
    }
    if track > song.playlist_tracks.len() {
        song.playlist_tracks.resize(track, PlaylistTrack::default());
    }
    song.playlist_tracks.insert(track, PlaylistTrack::default());
}

/// FL's "Clone" options: what comes along with the track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloneOptions {
    pub patterns: bool,
    pub audio_clips: bool,
    pub automations: bool,
    pub effects: bool,
    pub routing: bool,
    pub grouped_tracks: bool,
}

impl Default for CloneOptions {
    fn default() -> Self {
        Self { patterns: true, audio_clips: true, automations: true, effects: true, routing: false, grouped_tracks: false }
    }
}

/// Clones `tracks` right under the last one (after its group); each clone keeps the colour, locks, mute and grouping,
/// gets a unique name and the clips of the ticked kinds. Returns the first clone's index, or -1 when every track is
/// empty.
pub fn clone_tracks(song: &mut Song, tracks: &[i32], options: CloneOptions) -> i32 {
    if tracks.is_empty() {
        return -1;
    }
    let all_empty = tracks.iter().all(|&t| {
        let info = find_track(song, t);
        !any_clip_on(song, t) && info.map(|i| i.name.is_empty() && i.colour == 0 && i.mode == PlaylistTrackMode::Unassigned).unwrap_or(true)
    });
    if all_empty {
        return -1;
    }
    let mut at = tracks[tracks.len() - 1] + 1;
    while (at as usize) < song.playlist_tracks.len() && song.playlist_tracks[at as usize].grouped {
        at += 1;
    }
    let first_clone = at;
    for &from in tracks {
        insert_track(song, at);
        let info = find_track(song, from).cloned().unwrap_or_default();
        let clone = PlaylistTrack {
            colour: info.colour,
            locked_to_content: info.locked_to_content,
            icon: info.icon,
            locked_height: info.locked_height,
            height: info.height,
            muted: info.muted,
            performance: info.performance.clone(),
            grouped: info.grouped && at > 0,
            ..Default::default()
        };
        song.playlist_tracks[at as usize] = clone;
        song.playlist_tracks[at as usize].nest = if info.grouped { info.nest } else { 0 };
        if !info.name.is_empty() {
            song.playlist_tracks[at as usize].name = unique_track_name(song, &info.name, at);
        }

        let mut new_channel = -1;
        if info.mode == PlaylistTrackMode::Audio && trackmodes::make_audio_track(song, at) {
            let mixer = song.playlist_tracks[at as usize].mixer_track;
            if mixer > 0 && info.mixer_track > 0 && (info.mixer_track as usize) < song.mixer.size() && (mixer as usize) < song.mixer.size() {
                if options.effects {
                    song.mixer.edit()[mixer as usize].effects = song.mixer[info.mixer_track as usize].effects.clone();
                }
                if options.routing {
                    song.mixer.edit()[mixer as usize].sends = song.mixer[info.mixer_track as usize].sends.clone();
                    song.mixer.edit()[mixer as usize].to_master = song.mixer[info.mixer_track as usize].to_master;
                }
            }
        } else if info.mode == PlaylistTrackMode::Instrument && info.channel >= 0 && (info.channel as usize) < song.channels.size() {
            new_channel = rackops::clone_channel(song, info.channel);
            if new_channel >= 0 {
                trackmodes::make_instrument_track(song, at, new_channel);
            }
        }

        let mut copies = Vec::new();
        for c in song.playlist.iter() {
            if c.track != from {
                continue;
            }
            if (c.kind == ClipKind::Pattern && !options.patterns)
                || (c.kind == ClipKind::Audio && !options.audio_clips)
                || (c.kind == ClipKind::Automation && !options.automations)
            {
                continue;
            }
            let mut copy = c.clone();
            copy.track = at;
            copies.push(copy);
        }
        if new_channel >= 0 {
            let mut pattern_for: BTreeMap<i32, i32> = BTreeMap::new();
            for c in &mut copies {
                if c.kind == ClipKind::Pattern && c.pattern >= 0 && (c.pattern as usize) < song.patterns.len() {
                    let mapped = *pattern_for.entry(c.pattern).or_insert_with(|| {
                        let mut p = song.patterns[c.pattern as usize].clone();
                        for n in p.notes.edit() {
                            if n.channel == info.channel {
                                n.channel = new_channel;
                            }
                        }
                        p.name = song.channels[new_channel as usize].name.clone();
                        song.patterns.push(p);
                        song.patterns.len() as i32 - 1
                    });
                    c.pattern = mapped;
                }
            }
        }
        let first_copy = song.playlist.size() as i32;
        song.playlist.extend(copies);
        if info.mode == PlaylistTrackMode::Audio {
            let touched: Vec<i32> = (first_copy..song.playlist.size() as i32)
                .filter(|&i| song.playlist[i as usize].kind == ClipKind::Audio)
                .collect();
            if !touched.is_empty() {
                trackmodes::follow_audio_tracks(song, &touched, true);
            }
        }
        at += 1;
    }
    noteedit::normalize_folders(song);
    first_clone
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::meter::PPQ;
    use lynx_core::song::note::Note;
    use lynx_core::song::ChannelDef;

    fn song_with_patterns(count: usize) -> Song {
        let mut song = Song::default();
        song.playlist.assign(Vec::new());
        song.playlist_tracks.clear();
        song.patterns.resize(count, Default::default());
        for (i, p) in song.patterns.iter_mut().enumerate() {
            p.name = format!("P{}", i + 1);
            p.notes.clear();
            p.colour = 0xFF00_0000 + i as u32;
        }
        song
    }

    fn pattern_clip(pattern: i32, track: i32, start: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Pattern, pattern, track, start, length, ..Default::default() }
    }

    fn audio_clip(channel: i32, track: i32, start: i64, length: i64) -> Clip {
        Clip { kind: ClipKind::Audio, channel, pattern: 0, track, start, length, ..Default::default() }
    }

    fn add_audio_channel(song: &mut Song, name: &str) -> i32 {
        song.channels.push(ChannelDef { name: name.into(), instrument: InstrumentKind::AudioClip, ..Default::default() });
        song.channels.size() as i32 - 1
    }

    #[test]
    fn lock_to_content_paints_the_dominant_clip() {
        let bar = 4 * 96;
        let mut song = song_with_patterns(3);
        song.playlist.push(pattern_clip(1, 2, 0, bar));
        song.playlist.push(pattern_clip(1, 2, bar, bar));
        song.playlist.push(pattern_clip(2, 2, 2 * bar, 2 * bar));
        assert_eq!(dominant_clip(&song, 2), 0);
        assert_eq!(dominant_clip(&song, 5), -1);

        let mut c = pattern_clip(0, 2, 5 * bar, bar / 2);
        assert!(!apply_lock_to_content(&song, &mut c) && c.pattern == 0);

        toggle_lock_to_content(&mut song, &[2]);
        assert!(song.playlist_tracks.len() > 2 && song.playlist_tracks[2].locked_to_content);
        assert_eq!(song.playlist_tracks[2].icon, 93);
        assert!(song.playlist_tracks[2].name == "P2" && song.playlist_tracks[2].colour == song.patterns[1].colour);
        assert!(apply_lock_to_content(&song, &mut c));
        assert!(c.pattern == 1 && c.length == bar && c.start == 5 * bar && c.track == 2);
        let mut other = pattern_clip(2, 2, 7 * bar, bar);
        assert!(!apply_lock_to_content(&song, &mut other) && other.pattern == 2);
        toggle_lock_to_content(&mut song, &[6]);
        let mut free = pattern_clip(0, 6, 0, bar);
        assert!(!apply_lock_to_content(&song, &mut free) && free.pattern == 0);

        toggle_lock_to_content(&mut song, &[2, 6]);
        assert!(!song.playlist_tracks[2].locked_to_content && !song.playlist_tracks[6].locked_to_content);
        assert_eq!(song.playlist_tracks[2].icon, 0);
        song.playlist_tracks[2].name = "Drums".into();
        toggle_lock_to_content(&mut song, &[2]);
        assert_eq!(song.playlist_tracks[2].name, "Drums");
        assert!(song.playlist_tracks[2].locked_to_content && song.playlist_tracks[2].icon == 93);
    }

    #[test]
    fn lock_all_and_the_resize_answer() {
        let mut song = song_with_patterns(2);
        song.playlist.push(pattern_clip(1, 0, 0, 96));
        song.playlist_tracks.resize(3, PlaylistTrack::default());
        song.playlist_tracks[1].height = 60;
        lock_all(&mut song, 4, true, false);
        assert!(song.playlist_tracks.len() >= 4);
        assert!(song.playlist_tracks[0].locked_to_content && song.playlist_tracks[3].locked_to_content);
        assert_eq!(song.playlist_tracks[0].name, "P2");
        assert!(song.playlist_tracks[1].height == 60 && song.playlist_tracks[1].locked_height == -1);
        lock_all(&mut song, 4, true, true);
        assert!(song.playlist_tracks[1].locked_height == 1 && song.playlist_tracks[1].height == 0);
        lock_all(&mut song, 4, false, true);
        assert!(!song.playlist_tracks[1].locked_to_content && song.playlist_tracks[1].locked_height == -1);
    }

    #[test]
    fn lock_to_this_size() {
        let mut song = song_with_patterns(1);
        assert!(!is_size_locked(&song, 3));
        toggle_size_lock(&mut song, &[3, 4], 57);
        assert!(is_size_locked(&song, 3) && song.playlist_tracks[3].locked_height == 57 && song.playlist_tracks[4].locked_height == 57);
        toggle_size_lock(&mut song, &[3], 99);
        assert!(!is_size_locked(&song, 3) && song.playlist_tracks[3].locked_height == -57);
        toggle_size_lock(&mut song, &[3], 40);
        assert_eq!(song.playlist_tracks[3].locked_height, 40);
        unlock_size(&mut song.playlist_tracks[3]);
        assert_eq!(song.playlist_tracks[3].locked_height, -40);
        let mut fresh = PlaylistTrack::default();
        unlock_size(&mut fresh);
        assert_eq!(fresh.locked_height, -1);
    }

    #[test]
    fn send_patterns_here() {
        let bar = 4 * 96;
        let mut song = song_with_patterns(3);
        song.playlist.push(pattern_clip(1, 0, 0, bar));
        song.playlist.push(pattern_clip(1, 3, bar, bar));
        song.playlist.push(pattern_clip(2, 1, 0, bar));
        let ch = add_audio_channel(&mut song, "Loop");
        song.playlist.push(audio_clip(ch, 2, 0, bar));
        song.current_pattern = 1;
        assert_eq!(send_pattern_instances_here(&mut song, 5, &[]), 2);
        assert!(song.playlist[0].track == 5 && song.playlist[1].track == 5 && song.playlist[1].start == bar);
        assert_eq!(song.playlist[2].track, 1);
        assert!(song.playlist_tracks.len() > 5 && song.playlist_tracks[5].name == "P2");
        assert_eq!(send_pattern_instances_here(&mut song, 7, &[2, 3]), 1);
        assert!(song.playlist[2].track == 7 && song.playlist[3].track == 2);
    }

    #[test]
    fn reset_empty_tracks_and_groups() {
        let mut song = song_with_patterns(1);
        song.playlist.push(pattern_clip(0, 1, 0, 96));
        song.playlist_tracks.resize(6, PlaylistTrack::default());
        song.playlist_tracks[0].name = "Empty but named".into();
        song.playlist_tracks[1].name = "Has clips".into();
        song.playlist_tracks[2].colour = 0xFF112233;
        song.playlist_tracks[3].height = 70;
        song.playlist_tracks[4].name = "Audio".into();
        song.playlist_tracks[4].mode = PlaylistTrackMode::Audio;
        song.playlist_tracks[4].mixer_track = 2;
        assert_eq!(reset_empty_tracks(&mut song), 2);
        assert!(song.playlist_tracks[0].name.is_empty() && song.playlist_tracks[2].colour == 0);
        assert!(song.playlist_tracks[1].name == "Has clips" && song.playlist_tracks[3].height == 70 && song.playlist_tracks[4].name == "Audio");

        song.playlist_tracks[1].grouped = true;
        song.playlist_tracks[4].grouped = true;
        set_all_groups_collapsed(&mut song, true);
        assert!(song.playlist_tracks[0].collapsed && song.playlist_tracks[3].collapsed && !song.playlist_tracks[2].collapsed);
        set_all_groups_collapsed(&mut song, false);
        assert!(!song.playlist_tracks[0].collapsed && !song.playlist_tracks[3].collapsed);
    }

    #[test]
    fn purge_unused_audio() {
        let mut song = song_with_patterns(1);
        let before = song.channels.size();
        let used = add_audio_channel(&mut song, "Used");
        let unused = add_audio_channel(&mut song, "Unused");
        let stored = add_audio_channel(&mut song, "In arrangement 2");
        song.playlist.push(audio_clip(used, 0, 0, 96));
        let mut arrangement = lynx_core::song::project::Arrangement::default();
        arrangement.name = "Arrangement 2".into();
        arrangement.clips.push(audio_clip(stored, 0, 0, 96));
        song.arrangements.push(arrangement);
        assert_eq!(unused_audio_clip_channels(&song), vec![unused]);
        assert_eq!(purge_unused_audio_clips(&mut song), 1);
        assert_eq!(song.channels.size(), before + 2);
        assert_eq!(song.channels[used as usize].name, "Used");
        assert_eq!(song.channels.back().unwrap().name, "In arrangement 2");
        assert!(song.playlist.size() == 1 && song.playlist[0].channel == used);
    }

    #[test]
    fn unique_names_and_tracks_to_clone() {
        let mut song = song_with_patterns(1);
        song.playlist_tracks.resize(5, PlaylistTrack::default());
        song.playlist_tracks[1].name = "Lead".into();
        song.playlist_tracks[3].name = "Lead 2".into();
        assert_eq!(unique_track_name(&song, "Solo", -1), "Solo");
        assert_eq!(unique_track_name(&song, "Lead", -1), "Lead 3");
        assert_eq!(unique_track_name(&song, "Lead", 3), "Lead 2");

        let mut g = song_with_patterns(1);
        g.playlist_tracks.resize(3, PlaylistTrack::default());
        g.playlist_tracks[1].grouped = true;
        assert_eq!(tracks_to_clone(&g, vec![0], true), vec![0, 1]);
        assert_eq!(tracks_to_clone(&g, vec![0], false), vec![0]);
    }

    #[test]
    fn stretch_with_and_without_variants() {
        let bar = 4 * 96;
        let mut song = song_with_patterns(1);
        let ch = add_audio_channel(&mut song, "Loop");
        song.playlist.push(audio_clip(ch, 0, 0, bar));
        song.playlist.push(audio_clip(ch, 1, 0, bar));
        song.playlist.edit()[1].offset = 96;
        assert_eq!(clips_of_channel(&song, ch), 2);

        let before = song.playlist.as_slice().to_vec();
        stretch_audio_clip(&mut song, &before, 0, 0, 2 * bar, true);
        assert!(song.playlist[0].length == 2 * bar && (song.playlist[0].stretch - 2.0).abs() < 1e-9);
        assert!(song.playlist[1].length == bar && song.playlist[1].stretch == 1.0);
        assert!(is_variant(&song.playlist[0]) && !is_variant(&song.playlist[1]));

        song.playlist.assign(before.clone());
        stretch_audio_clip(&mut song, &before, 0, 0, 2 * bar, false);
        assert!((song.playlist[1].stretch - 2.0).abs() < 1e-9 && song.playlist[1].length == 2 * bar && song.playlist[1].offset == 2 * 96);

        song.playlist.assign(before.clone());
        song.playlist.edit()[0].pitch = 3.0;
        let before = song.playlist.as_slice().to_vec();
        stretch_audio_clip(&mut song, &before, 0, 0, bar / 2, false);
        assert!((song.playlist[0].stretch - 0.5).abs() < 1e-9 && song.playlist[1].stretch == 1.0);

        song.playlist.assign(before.clone());
        stretch_audio_clip(&mut song, &before, 1, bar / 2, bar / 2, true);
        assert!(song.playlist[1].start == bar / 2 && song.playlist[1].end() == bar && (song.playlist[1].stretch - 0.5).abs() < 1e-9);
        let _ = Note::default();
    }
    #[test]
    fn merge_pattern_clips_test() {
        let bar = 4 * PPQ;
        let mut song = song_with_patterns(3);
        let mut n = Note { length: PPQ / 2, channel: 0, key: 60, start: 0, ..Default::default() };
        song.patterns[0].notes.push(n.clone());
        n.start = PPQ * 3;
        n.key = 62;
        song.patterns[0].notes.push(n.clone());
        n.start = PPQ;
        n.key = 70;
        song.patterns[2].notes.push(n);
        song.playlist.push(pattern_clip(2, 4, 3 * bar, bar));
        song.playlist.edit()[0].offset = PPQ;
        song.playlist.push(pattern_clip(0, 1, 2 * bar, bar));
        let ch = add_audio_channel(&mut song, "Loop");
        song.playlist.push(audio_clip(ch, 0, 0, bar));

        assert_eq!(merge_pattern_clips(&mut song, &[0]).0, MergeResult::NotEnough);
        assert_eq!(merge_pattern_clips(&mut song, &[0, 2]).0, MergeResult::MixedKinds);
        let (result, added) = merge_pattern_clips(&mut song, &[0, 1]);
        assert_eq!(result, MergeResult::Merged);
        assert_eq!(song.patterns.len(), 4);
        assert_eq!(song.patterns[1].name, "P1 #2 (merged)");
        assert_eq!(song.patterns[1].colour, song.patterns[0].colour);
        assert_eq!(song.patterns[2].name, "P2");
        assert_eq!(song.playlist.size(), 2);
        assert_eq!(added, 1);
        let m = &song.playlist[1];
        assert!(m.kind == ClipKind::Pattern && m.pattern == 1 && m.track == 1 && m.start == 2 * bar && m.length == 2 * bar);
        let notes = &song.patterns[1].notes;
        assert_eq!(notes.size(), 3);
        assert!(notes[0].start == 0 && notes[0].key == 60);
        assert!(notes[1].start == PPQ * 3 && notes[1].key == 62);
        assert!(notes[2].start == bar && notes[2].key == 70);
        assert!(song.playlist[0].kind == ClipKind::Audio && song.playlist[0].channel == ch);
        assert_eq!(merge_candidates(&song, &[]).len(), 2);
    }

    #[test]
    fn clone_tracks_test() {
        let bar = 4 * PPQ;
        let mut song = song_with_patterns(2);
        song.playlist_tracks.resize(5, PlaylistTrack::default());
        song.playlist_tracks[1].name = "Lead".into();
        song.playlist_tracks[1].colour = 0xFF445566;
        song.playlist_tracks[1].locked_to_content = true;
        song.playlist_tracks[3].name = "Lead 2".into();
        song.playlist.push(pattern_clip(1, 1, 0, bar));
        let ch = add_audio_channel(&mut song, "Vox");
        song.playlist.push(audio_clip(ch, 1, bar, bar));
        song.playlist.push(pattern_clip(0, 2, 0, bar));

        assert_eq!(clone_tracks(&mut song, &[4], CloneOptions::default()), -1);
        let options = CloneOptions { audio_clips: false, ..Default::default() };
        let first = clone_tracks(&mut song, &[1], options);
        assert_eq!(first, 2);
        assert_eq!(song.playlist_tracks[2].name, "Lead 3");
        assert_eq!(song.playlist_tracks[2].colour, 0xFF445566);
        assert!(song.playlist_tracks[2].locked_to_content);
        let mut patterns = 0;
        let mut audio = 0;
        for c in song.playlist.iter() {
            if c.track == 2 {
                if c.kind == ClipKind::Audio { audio += 1 } else { patterns += 1 }
            }
        }
        assert!(patterns == 1 && audio == 0);
        assert!(song.playlist.iter().any(|c| c.track == 3 && c.pattern == 0));
        assert_eq!(unique_track_name(&song, "Solo", -1), "Solo");

        let mut g = song_with_patterns(1);
        g.playlist_tracks.resize(3, PlaylistTrack::default());
        g.playlist_tracks[1].grouped = true;
        g.playlist.push(pattern_clip(0, 0, 0, bar));
        g.playlist.push(pattern_clip(0, 1, 0, bar));
        assert_eq!(tracks_to_clone(&g, vec![0], true), vec![0, 1]);
        assert_eq!(tracks_to_clone(&g, vec![0], false), vec![0]);
        assert_eq!(clone_tracks(&mut g, &[0, 1], CloneOptions::default()), 2);
        assert!(!g.playlist_tracks[2].grouped && g.playlist_tracks[3].grouped);
    }

    #[test]
    fn automation_merge_state() {
        let mut song = song_with_patterns(0);
        for (start, points) in [(0i64, vec![(0i64, 0.0f32), (100, 1.0)]), (100, vec![(0, 1.0), (100, 0.0)])] {
            song.automations.push(Automation {
                name: format!("A{start}"),
                points: lynx_core::cowvector::CowVector::from_vec(
                    points.into_iter().map(|(tick, value)| AutomationPoint { tick, value, ..Default::default() }).collect(),
                ),
                ..Default::default()
            });
            song.playlist.push(Clip {
                kind: ClipKind::Automation,
                automation: song.automations.size() as i32 - 1,
                start,
                length: 100,
                ..Default::default()
            });
        }
        assert_eq!(check_automation_merge(&song, &[0]), AutomationMergeCheck::TooFew);
        assert_eq!(check_automation_merge(&song, &[0, 1]), AutomationMergeCheck::Ok);
        assert!(!automation_links_conflict(&song, &[0, 1]));
        let samples = automation_merge_samples(&song, &[0, 1]);
        assert_eq!(samples.events.first().unwrap().tick, 0);
        assert_eq!(samples.events.last().unwrap().tick, 200);
        // the lossy path goes through the events-to-automation tool
        let mut lossy = song.clone();
        let added = merge_automation_clips_lossy(&mut lossy, &[0, 1], AutomationLinks::KeepFirst, 0.5);
        assert!(added >= 0);
        assert_eq!(lossy.playlist.size(), 1);
        let added = merge_automation_clips(&mut song, &[0, 1], AutomationLinks::KeepFirst);
        assert_eq!(added, 0);
        assert_eq!(song.playlist.size(), 1);
        assert_eq!(song.playlist[0].length, 200);
    }

}
