//! The local control adapter's Playlist transaction: build and validate a copy, then let the
//! message-thread adapter commit it as one undo step. Port of `src/engine/RemotePlaylistEdits.h`.

use lynx_core::song::channel::InstrumentKind;
use lynx_core::song::clip::{Clip, ClipKind};
use lynx_core::song::session_ids;
use lynx_core::song::song::Song;

pub const MAX_TICK: i64 = 1_000_000_000;
pub const MAX_TRACK: i32 = 499;
pub const MAX_CLIPS: usize = 100_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Patch {
    pub track: Option<i32>,
    pub start: Option<i64>,
    pub length: Option<i64>,
    pub offset: Option<i64>,
    pub fade_in: Option<i64>,
    pub fade_out: Option<i64>,
    pub offset_fraction: Option<f32>,
    pub gain: Option<f32>,
    pub pan: Option<f32>,
    pub pitch: Option<f32>,
    pub stretch: Option<f64>,
    pub muted: Option<bool>,
    pub reversed: Option<bool>,
}

impl Patch {
    pub fn empty(&self) -> bool {
        self == &Patch::default()
    }

    pub fn has_audio_fields(&self) -> bool {
        self.fade_in.is_some()
            || self.fade_out.is_some()
            || self.offset_fraction.is_some()
            || self.gain.is_some()
            || self.pan.is_some()
            || self.pitch.is_some()
            || self.stretch.is_some()
            || self.reversed.is_some()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    Add,
    #[default]
    Update,
    Duplicate,
    Remove,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub action: Action,
    pub clip_id: u64,
    pub kind: ClipKind,
    pub source: i32,
    pub patch: Patch,
}

impl Default for Edit {
    fn default() -> Self {
        Self { action: Action::Update, clip_id: 0, kind: ClipKind::Pattern, source: -1, patch: Patch::default() }
    }
}

#[derive(Clone, Debug)]
pub struct Transaction {
    pub song: Song,
    pub created: Vec<u64>,
    pub updated: usize,
    pub removed: usize,
}

fn fail<T>(message: &str) -> Result<T, String> {
    Err(message.to_owned())
}

fn writable_track(song: &Song, track: i32) -> Result<(), String> {
    if !(0..=MAX_TRACK).contains(&track) {
        return fail("Playlist track must be between 0 and 499");
    }
    if track < song.playlist_tracks.len() as i32 && song.playlist_tracks[track as usize].locked_to_content {
        return fail("Remote does not edit Playlist tracks locked to content; unlock the track first");
    }
    Ok(())
}

fn validate_clip(song: &Song, clip: &Clip) -> Result<(), String> {
    writable_track(song, clip.track)?;
    if clip.start < 0
        || clip.start > MAX_TICK
        || clip.length < 1
        || clip.length > MAX_TICK
        || clip.start > MAX_TICK - clip.length
        || clip.offset < 0
        || clip.offset > MAX_TICK
        || clip.offset > MAX_TICK - clip.length
    {
        return fail("Clip timing exceeds the supported nonnegative tick range");
    }
    match clip.kind {
        ClipKind::Pattern => {
            if clip.pattern < 0 || clip.pattern >= song.patterns.len() as i32 {
                return fail("Pattern source is unavailable");
            }
        }
        ClipKind::Audio => {
            if clip.channel < 0
                || clip.channel >= song.channels.size() as i32
                || song.channels[clip.channel as usize].instrument != InstrumentKind::AudioClip
            {
                return fail("Audio source must be an existing audio-clip channel");
            }
        }
        ClipKind::Automation => {
            if clip.automation < 0 || clip.automation >= song.automations.size() as i32 {
                return fail("Automation source is unavailable");
            }
        }
    }
    if clip.kind == ClipKind::Audio
        && (clip.fade_in < 0
            || clip.fade_out < 0
            || clip.fade_in > clip.length
            || clip.fade_out > clip.length
            || !clip.offset_fraction.is_finite()
            || !(-0.5..=0.5).contains(&clip.offset_fraction)
            || !clip.gain.is_finite()
            || !(0.0..=64.0).contains(&clip.gain)
            || !clip.pan.is_finite()
            || !(-1.0..=1.0).contains(&clip.pan)
            || !clip.pitch.is_finite()
            || !(-12.0..=12.0).contains(&clip.pitch)
            || !clip.stretch.is_finite()
            || !(0.01..=100.0).contains(&clip.stretch))
    {
        return fail("Audio clip settings exceed their supported ranges");
    }
    Ok(())
}

fn apply_patch(clip: &mut Clip, patch: &Patch) -> Result<(), String> {
    if clip.kind != ClipKind::Audio && patch.has_audio_fields() {
        return fail("Audio-only properties require an audio clip");
    }
    if let Some(track) = patch.track {
        clip.track = track;
    }
    if let Some(start) = patch.start {
        clip.start = start;
    }
    if let Some(length) = patch.length {
        clip.length = length;
    }
    if let Some(offset) = patch.offset {
        clip.offset = offset;
    }
    if let Some(fade_in) = patch.fade_in {
        clip.fade_in = fade_in;
    }
    if let Some(fade_out) = patch.fade_out {
        clip.fade_out = fade_out;
    }
    if let Some(offset_fraction) = patch.offset_fraction {
        clip.offset_fraction = offset_fraction;
    }
    if let Some(gain) = patch.gain {
        clip.gain = gain;
    }
    if let Some(pan) = patch.pan {
        clip.pan = pan;
    }
    if let Some(pitch) = patch.pitch {
        clip.pitch = pitch;
    }
    if let Some(stretch) = patch.stretch {
        clip.stretch = stretch;
    }
    if let Some(muted) = patch.muted {
        clip.muted = muted;
    }
    if let Some(reversed) = patch.reversed {
        clip.reversed = reversed;
    }
    Ok(())
}

pub fn apply(original: &Song, edits: &[Edit]) -> Result<Transaction, String> {
    if edits.is_empty() || edits.len() > 128 {
        return fail("Playlist transaction needs between 1 and 128 edits");
    }
    let mut result = Transaction { song: original.clone(), created: Vec::new(), updated: 0, removed: 0 };
    for edit in edits {
        let found = if edit.action != Action::Add {
            if edit.clip_id == 0 {
                return fail("An existing nonzero clipId is required");
            }
            let index = result.song.playlist.iter().position(|clip| clip.uid == edit.clip_id);
            let Some(index) = index else {
                return fail("Playlist clipId is unavailable in the current arrangement");
            };
            writable_track(&result.song, result.song.playlist[index].track)?;
            Some(index)
        } else {
            None
        };
        if edit.action == Action::Remove {
            if !edit.patch.empty() {
                return fail("Remove cannot change clip properties");
            }
            result.song.playlist.erase(found.unwrap());
            result.removed += 1;
            continue;
        }
        if edit.action == Action::Update {
            if edit.patch.empty() {
                return fail("Update requires at least one changed clip property");
            }
            let mut clip = result.song.playlist[found.unwrap()].clone();
            apply_patch(&mut clip, &edit.patch)?;
            validate_clip(&result.song, &clip)?;
            result.song.playlist.edit()[found.unwrap()] = clip;
            result.updated += 1;
            continue;
        }
        if result.song.playlist.size() >= MAX_CLIPS {
            return fail("Playlist clip limit reached");
        }
        let mut clip = if edit.action == Action::Duplicate {
            result.song.playlist[found.unwrap()].clone()
        } else {
            if edit.patch.track.is_none() || edit.patch.start.is_none() || edit.patch.length.is_none() {
                return fail("Add requires track, start and length");
            }
            let mut clip = Clip::default();
            clip.kind = edit.kind;
            match edit.kind {
                ClipKind::Pattern => clip.pattern = edit.source,
                ClipKind::Audio => clip.channel = edit.source,
                ClipKind::Automation => clip.automation = edit.source,
            }
            clip
        };
        apply_patch(&mut clip, &edit.patch)?;
        validate_clip(&result.song, &clip)?;
        clip.uid = session_ids::next(&mut result.song);
        if clip.uid == 0 {
            return fail("Cannot allocate a Playlist clip identity");
        }
        result.created.push(clip.uid);
        result.song.playlist.push(clip);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::session_ids;

    fn fixture() -> Song {
        let mut song = Song::default();
        song.patterns.resize(1, Default::default());
        song.channels.edit().resize(1, Default::default());
        song.channels[0].instrument = InstrumentKind::AudioClip;
        song.automations.edit().resize(1, Default::default());
        song.playlist_tracks.resize(3, Default::default());
        let audio = Clip {
            kind: ClipKind::Audio,
            channel: 0,
            track: 1,
            start: 960,
            length: 1920,
            offset: 77,
            offset_fraction: 0.2,
            fade_in: 30,
            fade_out: 80,
            gain: 1.3,
            pan: -0.3,
            pitch: 4.0,
            reversed: true,
            stretch: 1.25,
            muted: true,
            crossfade_in: 23,
            crossfade_out: 45,
            ..Default::default()
        };
        song.playlist.push(audio);
        session_ids::normalize(&mut song);
        song
    }

    // tests/RemotePlaylistEditsTests.cpp
    #[test]
    fn transactions() {
        let song = fixture();
        let original = song.clone();
        let mut move_ = Edit { clip_id: song.playlist[0].uid, ..Default::default() };
        move_.patch.start = Some(3840);
        let moved = apply(&song, &[move_.clone()]).unwrap();
        let mut expected = song.playlist[0].clone();
        expected.start = 3840;
        assert_eq!(moved.song.playlist[0], expected);
        assert_eq!(song.playlist, original.playlist);

        let mut duplicate = Edit { action: Action::Duplicate, clip_id: song.playlist[0].uid, ..Default::default() };
        duplicate.patch.track = Some(2);
        let copied = apply(&song, &[duplicate]).unwrap();
        let mut expected = song.playlist[0].clone();
        expected.track = 2;
        expected.uid = copied.song.playlist[1].uid;
        assert_eq!(copied.song.playlist[1], expected);
        assert_ne!(expected.uid, song.playlist[0].uid);
        assert_eq!(copied.created.len(), 1);

        let add = Edit {
            action: Action::Add,
            kind: ClipKind::Pattern,
            source: 0,
            patch: Patch { track: Some(0), start: Some(0), length: Some(960), ..Default::default() },
            ..Default::default()
        };
        let remove = Edit { action: Action::Remove, clip_id: song.playlist[0].uid, ..Default::default() };
        let replaced = apply(&song, &[add.clone(), remove]).unwrap();
        assert_eq!(replaced.song.playlist.size(), 1);
        assert_eq!(replaced.song.playlist[0].kind, ClipKind::Pattern);
        assert_eq!(replaced.created.len(), 1);
        assert_eq!(replaced.removed, 1);

        let mut invalid = move_.clone();
        invalid.patch.start = Some(MAX_TICK);
        assert!(apply(&song, &[move_.clone(), invalid]).is_err());
        assert_eq!(song.playlist, original.playlist);

        let mut invalid = add.clone();
        invalid.source = 5;
        assert!(apply(&song, &[invalid]).is_err());
        let mut invalid = move_.clone();
        invalid.clip_id = 0;
        assert!(apply(&song, &[invalid]).is_err());
        let mut invalid = move_.clone();
        invalid.patch.stretch = Some(f64::INFINITY);
        assert!(apply(&song, &[invalid]).is_err());
        let mut invalid = move_.clone();
        invalid.patch.length = Some(1);
        assert!(apply(&song, &[invalid]).is_err());
        let mut invalid = add.clone();
        invalid.patch.gain = Some(2.0);
        assert!(apply(&song, &[invalid]).is_err());

        let mut locked = song.clone();
        locked.playlist_tracks[1].locked_to_content = true;
        assert!(apply(&locked, &[move_.clone()]).is_err());
        let mut locked = song.clone();
        locked.playlist_tracks[2].locked_to_content = true;
        assert!(apply(&locked, &[Edit { action: Action::Duplicate, clip_id: song.playlist[0].uid, patch: Patch { track: Some(2), ..Default::default() }, ..Default::default() }]).is_err());
        assert!(apply(&song, &[]).is_err());
        assert!(apply(&song, &vec![move_; 129]).is_err());
    }

    // RemotePlaylistEdits.h: add, update, duplicate and remove in one transaction; each
    // action's own refusals.
    #[test]
    fn combined_edits_and_action_refusals() {
        let song = fixture();
        let source = song.playlist[0].clone();
        let add = Edit {
            action: Action::Add,
            kind: ClipKind::Pattern,
            source: 0,
            patch: Patch { track: Some(0), start: Some(0), length: Some(960), ..Default::default() },
            ..Default::default()
        };
        let first = apply(&song, &[add.clone()]).unwrap();
        let new_uid = first.created[0];
        let update = Edit {
            action: Action::Update,
            clip_id: new_uid,
            patch: Patch { start: Some(480), ..Default::default() },
            ..Default::default()
        };
        let duplicate = Edit {
            action: Action::Duplicate,
            clip_id: source.uid,
            patch: Patch { track: Some(2), ..Default::default() },
            ..Default::default()
        };
        let remove = Edit { action: Action::Remove, clip_id: source.uid, ..Default::default() };
        let all = apply(&song, &[add, update, duplicate, remove]).unwrap();
        assert_eq!(all.song.playlist.size(), 2);
        assert_eq!(all.song.playlist[0].uid, new_uid);
        assert_eq!(all.song.playlist[0].start, 480);
        assert_eq!(all.song.playlist[1].track, 2);
        assert_eq!(all.song.playlist[1].pan, source.pan);
        assert_eq!(all.created.len(), 2);
        assert_eq!(all.created[0], new_uid);
        assert_eq!(all.updated, 1);
        assert_eq!(all.removed, 1);

        let empty_update = Edit { action: Action::Update, clip_id: source.uid, ..Default::default() };
        assert!(apply(&song, &[empty_update]).is_err());
        let remove_with_patch = Edit {
            action: Action::Remove,
            clip_id: source.uid,
            patch: Patch { start: Some(1), ..Default::default() },
            ..Default::default()
        };
        assert!(apply(&song, &[remove_with_patch]).is_err());
        let add_without_fields = Edit { action: Action::Add, kind: ClipKind::Pattern, source: 0, ..Default::default() };
        assert!(apply(&song, &[add_without_fields]).is_err());
        let unknown = Edit {
            action: Action::Update,
            clip_id: 999,
            patch: Patch { start: Some(0), ..Default::default() },
            ..Default::default()
        };
        assert!(apply(&song, &[unknown]).is_err());
        let mut locked = song.clone();
        locked.playlist_tracks[2].locked_to_content = true;
        assert!(apply(&locked, &[Edit { action: Action::Duplicate, clip_id: source.uid, patch: Patch { track: Some(2), ..Default::default() }, ..Default::default() }]).is_err());
    }
}
