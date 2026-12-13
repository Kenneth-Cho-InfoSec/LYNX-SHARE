//! Note and Playlist editing helpers. Port of `core/NoteEdit.{h,cpp}` (the Playlist time
//! commands and the track-folder model; the Piano roll tools come in their own batches).

use super::clip::{split_clip, Clip};
use super::marker::Marker;
use super::playlist::PlaylistTrack;
use super::song::Song;

fn clamp_fades(c: &mut Clip) {
    c.fade_in = c.fade_in.clamp(0, c.length);
    c.fade_out = c.fade_out.clamp(0, c.length - c.fade_in);
}

// Moves the clip's left edge to `new_start` without moving its content (the offset follows).
pub fn trim_start(clip: &mut Clip, new_start: i64, min_length: i64) {
    let min_length = min_length.min(clip.length).max(1);
    let mut delta = new_start - clip.start;
    delta = delta.max(-clip.offset);
    delta = delta.max(-clip.start);
    delta = delta.min(clip.length - min_length);
    clip.start += delta;
    clip.offset += delta;
    clip.length -= delta;
    clamp_fades(clip);
}

// Slip: moves the content under the clip by `delta` ticks; the clip stays put.
pub fn slip(clip: &mut Clip, delta: i64) {
    clip.offset = (clip.offset - delta).max(0);
}

// `length` ticks of silence at `at`: clips starting at or after it (and markers) move right.
pub fn insert_time(clips: &mut [Clip], markers: &mut [Marker], at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    for c in clips.iter_mut() {
        if c.start >= at {
            c.start += length;
        }
    }
    for m in markers.iter_mut() {
        if m.tick >= at {
            m.tick += length;
        }
    }
}

// "Slice & insert space": the clips crossing `at` are cut there first, then `length` ticks are inserted.
pub fn slice_insert_time(clips: &mut Vec<Clip>, markers: &mut Vec<Marker>, at: i64, length: i64) {
    if length <= 0 {
        return;
    }
    let count = clips.len();
    for i in 0..count {
        if clips[i].start < at && clips[i].end() > at {
            let mut rest = split_clip(&mut clips[i], at, 0);
            clamp_fades(&mut clips[i]);
            clamp_fades(&mut rest);
            clips.push(rest);
        }
    }
    insert_time(clips, markers, at, length);
}

// Trim selection: the space after `to` and before `from` is deleted, so only the selection is left.
pub fn trim_time(clips: &mut Vec<Clip>, markers: &mut Vec<Marker>, from: i64, to: i64) {
    if to <= from {
        return;
    }
    let mut end = to;
    for c in clips.iter() {
        end = end.max(c.end());
    }
    for m in markers.iter() {
        end = end.max(m.tick + 1);
    }
    delete_time(clips, markers, to, end);
    delete_time(clips, markers, 0, from);
}

// [from, to) leaves the timeline: what lies inside is deleted, clips crossing an edge are cut, and
// everything after `to` (clips and markers) moves left.
pub fn delete_time(clips: &mut Vec<Clip>, markers: &mut Vec<Marker>, from: i64, to: i64) {
    let length = to - from;
    if length <= 0 {
        return;
    }
    let mut out = Vec::with_capacity(clips.len() + 4);
    for c in clips.iter() {
        let end = c.end();
        if end <= from {
            out.push(c.clone());
        } else if c.start >= to {
            let mut c = c.clone();
            c.start -= length;
            out.push(c);
        } else if c.start >= from && end <= to {
            // entirely inside: deleted
        } else {
            if c.start < from {
                let mut head = c.clone();
                head.length = from - c.start;
                clamp_fades(&mut head);
                out.push(head);
            }
            if end > to {
                let mut tail = c.clone();
                tail.offset = c.offset + (to - c.start);
                tail.length = end - to;
                tail.start = from;
                clamp_fades(&mut tail);
                out.push(tail);
            }
        }
    }
    *clips = out;

    let mut out = Vec::with_capacity(markers.len());
    for m in markers.iter() {
        if m.tick < from {
            out.push(m.clone());
        } else if m.tick >= to {
            let mut m = m.clone();
            m.tick -= length;
            out.push(m);
        }
    }
    *markers = out;
}

// ---- track folders (nested track groups) ----

fn grouped_flag(song: &Song, track: i32) -> bool {
    track > 0 && (track as usize) < song.playlist_tracks.len() && song.playlist_tracks[track as usize].grouped
}

pub fn folder_depth(song: &Song, track: i32) -> i32 {
    if !grouped_flag(song, track) {
        return 0;
    }
    1 + song.playlist_tracks[track as usize].nest.max(0)
}

pub fn folder_parent(song: &Song, track: i32) -> i32 {
    let d = folder_depth(song, track);
    if d == 0 {
        return -1;
    }
    let mut t = track - 1;
    while t >= 0 {
        if folder_depth(song, t) < d {
            return t;
        }
        t -= 1;
    }
    -1
}

pub fn folder_end(song: &Song, header: i32) -> i32 {
    if header < 0 {
        return header;
    }
    let d = folder_depth(song, header);
    let mut last = header;
    while ((last + 1) as usize) < song.playlist_tracks.len() && folder_depth(song, last + 1) > d {
        last += 1;
    }
    last
}

pub fn folder_children(song: &Song, header: i32) -> Vec<i32> {
    let end = folder_end(song, header);
    (header + 1..=end).filter(|&t| folder_parent(song, t) == header).collect()
}

pub fn is_group_header(song: &Song, track: i32) -> bool {
    track >= 0 && folder_depth(song, track + 1) > folder_depth(song, track)
}

pub fn group_header_of(song: &Song, track: i32) -> i32 {
    if track < 0 {
        return -1;
    }
    if is_group_header(song, track) {
        return track;
    }
    folder_parent(song, track)
}

pub fn group_members(song: &Song, header: i32) -> Vec<i32> {
    if header < 0 || !is_group_header(song, header) {
        return Vec::new();
    }
    let end = folder_end(song, header);
    (header + 1..=end).collect()
}

pub fn is_folded_away(song: &Song, track: i32) -> bool {
    let mut p = folder_parent(song, track);
    while p >= 0 {
        if (p as usize) < song.playlist_tracks.len() && song.playlist_tracks[p as usize].collapsed {
            return true;
        }
        p = folder_parent(song, p);
    }
    false
}

fn set_depth(song: &mut Song, track: i32, mut depth: i32) {
    if track <= 0 && depth > 0 {
        depth = 0; // (the first track is never grouped)
    }
    if song.playlist_tracks.len() <= track as usize {
        song.playlist_tracks.resize(track as usize + 1, PlaylistTrack::default());
    }
    let t = &mut song.playlist_tracks[track as usize];
    t.grouped = depth > 0;
    t.nest = (depth - 1).max(0);
}

// Every track is at most one level deeper than the track above it. True when it changed.
pub fn normalize_folders(song: &mut Song) -> bool {
    let mut changed = false;
    let mut previous = -1; // (none yet: the first track is 0)
    for t in 0..song.playlist_tracks.len() as i32 {
        if !song.playlist_tracks[t as usize].grouped && song.playlist_tracks[t as usize].nest != 0 {
            song.playlist_tracks[t as usize].nest = 0;
            changed = true;
        }
        let d = folder_depth(song, t);
        let allowed = previous + 1;
        if d > allowed {
            set_depth(song, t, allowed);
            changed = true;
        }
        previous = folder_depth(song, t);
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(start: i64, length: i64) -> Clip {
        Clip { start, length, offset: 0, ..Default::default() }
    }

    #[test]
    fn time_commands_cut_and_close() {
        let mut clips = vec![clip(0, 100), clip(100, 100), clip(50, 100)];
        let mut markers = vec![Marker { tick: 0, ..Default::default() }, Marker { tick: 120, ..Default::default() }];
        delete_time(&mut clips, &mut markers, 50, 150);
        // the first clip keeps its head, the second is cut and its tail moves to 50, the third is deleted
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].start, clips[0].length), (0, 50));
        assert_eq!((clips[1].start, clips[1].length), (50, 50));
        assert_eq!(markers.len(), 1);
        assert_eq!(markers[0].tick, 0);

        let mut clips = vec![clip(0, 100)];
        let mut markers = vec![];
        slice_insert_time(&mut clips, &mut markers, 50, 25);
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].length, 50);
        assert_eq!(clips[1].start, 75);
        assert_eq!(clips[1].length, 50);

        let mut clips = vec![clip(0, 100), clip(300, 100)];
        let mut markers = vec![Marker { tick: 400, ..Default::default() }];
        trim_time(&mut clips, &mut markers, 50, 200);
        // everything after `to` goes, the selection is left at the start
        assert_eq!(clips.len(), 1);
        assert_eq!((clips[0].start, clips[0].length), (0, 50));
        assert!(markers.is_empty());
    }

    #[test]
    fn trim_and_slip()
    {
        let mut c = clip(100, 200);
        c.offset = 20;
        trim_start(&mut c, 150, 10);
        assert_eq!((c.start, c.offset, c.length), (150, 70, 150));
        trim_start(&mut c, 0, 10); // (cannot go before the content)
        assert_eq!((c.start, c.offset, c.length), (80, 0, 220));
        let mut d = clip(0, 100);
        d.offset = 50;
        slip(&mut d, 40);
        assert_eq!(d.offset, 10);
        slip(&mut d, -100);
        assert_eq!(d.offset, 110);
    }

    #[test]
    fn nested_folders() {
        let mut s = Song::default();
        s.playlist_tracks.resize(5, PlaylistTrack::default());
        // header 0, member 1, header 2 inside it, member 3, then 4 outside
        s.playlist_tracks[1].grouped = true;
        s.playlist_tracks[2].grouped = true;
        s.playlist_tracks[2].nest = 1;
        s.playlist_tracks[3].grouped = true;
        s.playlist_tracks[3].nest = 2;
        assert_eq!(folder_depth(&s, 0), 0);
        assert_eq!(folder_depth(&s, 1), 1);
        assert_eq!(folder_depth(&s, 3), 3);
        assert_eq!(folder_parent(&s, 3), 2);
        assert_eq!(folder_end(&s, 0), 3);
        assert_eq!(folder_children(&s, 0), vec![1]);
        assert_eq!(folder_children(&s, 1), vec![2]);
        assert!(is_group_header(&s, 0));
        assert!(is_group_header(&s, 1)); // (a sub-folder)
        assert_eq!(group_header_of(&s, 3), 2);
        assert_eq!(group_members(&s, 0), vec![1, 2, 3]);
        s.playlist_tracks[0].collapsed = true;
        assert!(is_folded_away(&s, 3));
        // normalize: at most one level deeper than the track above
        s.playlist_tracks[1].grouped = false;
        s.playlist_tracks[2].nest = 5;
        assert!(normalize_folders(&mut s));
        assert_eq!(folder_depth(&s, 2), 1);
        assert!(!normalize_folders(&mut s));
    }
}
