//! The Notes window's texts: one note per project, Playlist track, mixer insert, marker and clip.
//!
//! The project text is FL's Comments. Every per-item text is saved apart from its item, so an
//! older LYNX opens the items as before and skips the notes. Nothing here plays: a note never
//! reaches the audio thread.
//!
//! Port of `core/ItemNotes.h`.

use std::collections::HashMap;

use lynx_core::song::{Clip, Song};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Project,
    Track,
    Insert,
    Marker,
    Clip,
}

pub const KIND_COUNT: usize = 5;

/// What the window edits: the kind and the item's index (Playlist track, Mixer insert, marker of
/// the current arrangement, clip of the Playlist); −1 = none of that kind is selected. Project
/// needs no index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub kind: Kind,
    pub index: i32,
}

impl Default for Target {
    fn default() -> Self {
        Self { kind: Kind::Project, index: -1 }
    }
}

impl Target {
    pub fn new(kind: Kind, index: i32) -> Self {
        Self { kind, index }
    }
}

pub fn kind_id(k: Kind) -> &'static str {
    match k {
        Kind::Track => "track",
        Kind::Insert => "insert",
        Kind::Marker => "marker",
        Kind::Clip => "clip",
        Kind::Project => "project",
    }
}

pub fn kind_from_id(id: &str) -> Kind {
    const KINDS: [Kind; KIND_COUNT] = [
        Kind::Project,
        Kind::Track,
        Kind::Insert,
        Kind::Marker,
        Kind::Clip,
    ];
    KINDS.into_iter().find(|&k| id == kind_id(k)).unwrap_or(Kind::Project)
}

/// The marker the notes of a playhead at `tick` belong to: the last Playlist marker at or before
/// it. Time signature changes are not markers here. −1 = none.
pub fn marker_at(song: &Song, tick: i64) -> i32 {
    let mut found = -1;
    for (i, m) in song.markers_ref().iter().enumerate() {
        if m.tick > tick {
            break;
        }
        if !m.is_signature() {
            found = i as i32;
        }
    }
    found
}

pub fn valid(song: &Song, t: Target) -> bool {
    let index = t.index;
    match t.kind {
        Kind::Project => true,
        Kind::Track => index >= 0 && (index as usize) < song.playlist_tracks.len(),
        Kind::Insert => index >= 0 && (index as usize) < song.mixer.len(),
        Kind::Marker => {
            index >= 0
                && (index as usize) < song.markers_ref().len()
                && !song.markers_ref()[index as usize].is_signature()
        }
        Kind::Clip => index >= 0 && (index as usize) < song.playlist.len(),
    }
}

pub fn clip_note<'a>(song: &'a Song, c: &Clip) -> &'a str {
    if c.note > 0 && (c.note as usize) <= song.clip_notes.len() {
        &song.clip_notes[c.note as usize - 1]
    } else {
        ""
    }
}

pub fn get(song: &Song, t: Target) -> String {
    if !valid(song, t) {
        return String::new();
    }
    let i = t.index as usize;
    match t.kind {
        Kind::Project => song.info.comments.clone(),
        Kind::Track => song.playlist_tracks[i].notes.clone(),
        Kind::Insert => song.mixer[i].notes.clone(),
        Kind::Marker => song.markers_ref()[i].notes.clone(),
        Kind::Clip => clip_note(song, &song.playlist[i]).to_string(),
    }
}

/// The read-only walk of every clip list, as `Song::forEachClipList` does on a const song.
fn for_each_clip_list_ref<F: FnMut(&[Clip])>(song: &Song, mut f: F) {
    f(song.playlist.vec());
    for i in 0..song.arrangements.len() {
        if i as i32 != song.current_arrangement {
            f(song.arrangements[i].clips.vec());
        }
    }
    if let Some(grid) = &song.clip_grid {
        f(&grid.clips);
    }
    for t in &song.playlist_tracks {
        for v in 0..t.versions.len() {
            if v as i32 != t.active_version {
                f(&t.versions[v].clips);
            }
        }
    }
}

/// How many clips (every clip list: the Playlist, the other arrangements, stored track versions,
/// the clip grid) use entry `note` (1-based).
pub fn uses(song: &Song, note: u16) -> i32 {
    let mut n = 0;
    for_each_clip_list_ref(song, |clips| {
        for c in clips {
            n += i32::from(c.note == note);
        }
    });
    n
}

/// Drops the entries no clip uses and numbers the rest again (in place of the order of first use).
pub fn compact(song: &mut Song) {
    let notes = std::mem::take(&mut song.clip_notes);
    let mut remap = vec![0u16; notes.len() + 1];
    let mut kept: Vec<String> = Vec::new();
    let mut visit = |clips: &mut Vec<Clip>| {
        for c in clips {
            if c.note == 0 || c.note as usize > notes.len() || notes[c.note as usize - 1].is_empty() {
                c.note = 0;
                continue;
            }
            if remap[c.note as usize] == 0 {
                kept.push(notes[c.note as usize - 1].clone());
                remap[c.note as usize] = kept.len() as u16;
            }
            c.note = remap[c.note as usize];
        }
    };
    // (only lists that hold a note are written to: the undo history keeps sharing the others)
    let any_note = |clips: &[Clip]| clips.iter().any(|c| c.note != 0);
    if any_note(song.playlist.vec()) {
        visit(song.playlist.edit());
    }
    for i in 0..song.arrangements.len() {
        if i as i32 != song.current_arrangement && any_note(song.arrangements[i].clips.vec()) {
            visit(song.arrangements[i].clips.edit());
        }
    }
    if let Some(grid) = &mut song.clip_grid {
        visit(&mut grid.clips);
    }
    for t in &mut song.playlist_tracks {
        for v in 0..t.versions.len() {
            if v as i32 != t.active_version {
                visit(&mut t.versions[v].clips);
            }
        }
    }
    song.clip_notes = kept;
}

/// Sets clip `index`'s text: an entry only this clip uses is changed in place; a shared one (a copy
/// of the clip) gives the clip its own; an empty text takes the clip's note away.
pub fn set_clip_note(song: &mut Song, index: i32, text: &str) {
    if index < 0 || index as usize >= song.playlist.len() {
        return;
    }
    let i = index as usize;
    let current = song.playlist[i].note;
    let own = current > 0
        && (current as usize) <= song.clip_notes.len()
        && uses(song, current) == 1;
    if text.is_empty() {
        song.playlist.edit()[i].note = 0;
        if own {
            song.clip_notes[current as usize - 1].clear();
        }
        return;
    }
    if own {
        song.clip_notes[current as usize - 1] = text.to_string();
        return;
    }
    if song.clip_notes.len() >= 0xffff {
        compact(song);
    }
    if song.clip_notes.len() >= 0xffff {
        return; // (65535 different clip notes in use: no room for one more)
    }
    song.clip_notes.push(text.to_string());
    song.playlist.edit()[i].note = song.clip_notes.len() as u16;
}

pub fn set(song: &mut Song, t: Target, text: &str) {
    if !valid(song, t) {
        return;
    }
    let i = t.index as usize;
    match t.kind {
        Kind::Project => song.info.comments = text.to_string(),
        Kind::Track => song.playlist_tracks[i].notes = text.to_string(),
        Kind::Insert => song.mixer[i].notes = text.to_string(),
        Kind::Marker => song.markers()[i].notes = text.to_string(),
        Kind::Clip => set_clip_note(song, t.index, text),
    }
}

/// Whether the project holds a per-item note (track, insert, marker or clip; the project notes are
/// FL's Comments).
pub fn any_item_note(song: &Song) -> bool {
    let mut clips = false;
    for_each_clip_list_ref(song, |list| {
        clips = clips || list.iter().any(|c| !clip_note(song, c).is_empty());
    });
    let mixer = song.mixer.vec();
    clips
        || song.playlist_tracks.iter().any(|t| !t.notes.is_empty())
        || mixer.iter().any(|t| !t.notes.is_empty())
        || song
            .arrangements
            .iter()
            .any(|a| a.markers.iter().any(|m| !m.notes.is_empty()))
}

/// A clip copied into another song (cross-project paste, track import): its note's text goes
/// along as an entry of `to`. `map` (from's 1-based entry → to's) is shared by one paste so copies
/// keep sharing their text.
pub fn carry(
    from: &Song,
    to: &mut Song,
    note: u16,
    map: &mut HashMap<u16, u16>,
) -> u16 {
    if note == 0 || note as usize > from.clip_notes.len() || from.clip_notes[note as usize - 1].is_empty() {
        return 0;
    }
    if let Some(&mapped) = map.get(&note) {
        return mapped;
    }
    if to.clip_notes.len() >= 0xffff {
        return 0;
    }
    to.clip_notes.push(from.clip_notes[note as usize - 1].clone());
    let mapped = to.clip_notes.len() as u16;
    map.insert(note, mapped);
    mapped
}
