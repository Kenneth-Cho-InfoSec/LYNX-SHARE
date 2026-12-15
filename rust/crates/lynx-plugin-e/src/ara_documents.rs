//! Port of the document / region / archive bookkeeping of `src/engine/AraHost.cpp` (round 190kx, ARA 2 hosting):
//! what the host keeps of every ARA plugin's document and every ARA channel's regions, independent of the ARA SDK and
//! of JUCE. `core/AraRegions.h` (the model mapping) is already ported in `lynx-plugin-c`; this is the layer above it.
//!
//! The C++ drives Celemony's ARA SDK model objects (`AudioSource`, `AudioModification`, `RegionSequence`,
//! `PlaybackRegion`) and JUCE's document controller. [`DocumentHost`] is the documented boundary: the SDK side
//! restores / stores a document's archive and applies a region plan to its renderers; everything that decides *what*
//! to restore, store or place is here and is checked without a plugin.
//!
//! Rules kept from the C++:
//! - the song's archive of a document that is not made yet stays pending; a made document keeps its own state;
//! - a pending archive replaces an earlier one of the same plugin (the newest project wins);
//! - an archive saved without its id is read with the plugin's own document archive id;
//! - a channel whose sample path changed starts over (its edits were for the old audio);
//! - a region that only moved is updated, a new one added, a gone one removed; only added / removed regions make the
//!   renderers follow;
//! - playback regions are time-stretched only when the clip is stretched *and* the plugin supports it.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::{AraDocumentArchive, Song, PPQ};
use lynx_plugin_c::ara_regions::{is_ara_channel, Region, TimeMap};

// ---------------------------------------------------------------------------------------------------------------
// Base64 (`juce::Base64`)

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `juce::Base64::toBase64`: standard alphabet, `=` padding.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

/// `juce::Base64::convertFromBase64`: whitespace is skipped, `=` padding ends a block, any other unknown character
/// fails the decode. The trailing bits of the last block are padding and are dropped.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut accum = 0u32;
    let mut bits = 0u32;
    for ch in text.bytes() {
        if ch.is_ascii_whitespace() {
            continue;
        }
        if ch == b'=' {
            bits = 0; // (the block's remaining bits were padding)
            continue;
        }
        let value = ALPHABET.iter().position(|&a| a == ch)? as u32;
        accum = (accum << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((accum >> bits) as u8);
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------------------------
// Archives (`AraHost::archives` / `sync`'s restore, `Song::araDocuments`)

/// What restoring a pending archive hands the document controller (the C++ `ArchiveIn`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveRestore {
    pub data: Vec<u8>,
    /// the plugin's document archive id: the saved one, else the plugin's own
    pub archive_id: String,
}

/// The restore of a pending archive, decoded; `document_archive_id` is the plugin's own id, used when the saved
/// archive carries none. None: the archive is not base64 (the C++ logs and leaves it pending).
pub fn archive_restore(archive: &AraDocumentArchive, document_archive_id: &str) -> Option<ArchiveRestore> {
    Some(ArchiveRestore {
        data: base64_decode(&archive.archive)?,
        archive_id: if archive.archive_id.is_empty() {
            document_archive_id.to_owned()
        } else {
            archive.archive_id.clone()
        },
    })
}

/// `sync`'s first step: the song's archives of documents that are not made yet become pending (a later one of the
/// same plugin replaces an earlier one).
pub fn merge_pending_archives(
    pending: &mut Vec<AraDocumentArchive>,
    song_archives: &[AraDocumentArchive],
    is_made: impl Fn(&str) -> bool,
) {
    for archive in song_archives {
        if is_made(&archive.plugin_id) {
            continue;
        }
        match pending.iter_mut().find(|p| p.plugin_id == archive.plugin_id) {
            Some(p) => *p = archive.clone(),
            None => pending.push(archive.clone()),
        }
    }
}

/// `AraHost::archives`: the made documents' archives, then the pending ones a made document does not cover (a
/// document not made again keeps what the project had).
pub fn archives_with_pending(stored: Vec<AraDocumentArchive>, pending: &[AraDocumentArchive]) -> Vec<AraDocumentArchive> {
    let mut out = stored;
    for p in pending {
        if !out.iter().any(|a| a.plugin_id == p.plugin_id) {
            out.push(p.clone());
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Regions (`regionProps` / `placeRegions`)

/// `ARA::kARAPlaybackTransformationNoChanges`.
pub const TRANSFORMATION_NO_CHANGES: u32 = 0;
/// `ARA::kARAPlaybackTransformationTimestretch`.
pub const TRANSFORMATION_TIMESTRETCH: u32 = 1 << 0;

/// The properties a playback region is made or updated with (`ARA::ARAPlaybackRegionProperties`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackRegionProps {
    pub transformation_flags: u32,
    pub start_in_modification_time: f64,
    pub duration_in_modification_time: f64,
    pub start_in_playback_time: f64,
    pub duration_in_playback_time: f64,
    pub name: String,
}

/// `regionProps`: a stretched clip is handed to the plugin as ARA time-stretching only when the plugin supports the
/// transformation; otherwise the plugin gets the timeline duration and no changes.
pub fn region_props(region: &Region, stretch_supported: bool, name: &str) -> PlaybackRegionProps {
    let stretch = region.stretched() && stretch_supported;
    PlaybackRegionProps {
        transformation_flags: if stretch { TRANSFORMATION_TIMESTRETCH } else { TRANSFORMATION_NO_CHANGES },
        start_in_modification_time: region.source_start,
        duration_in_modification_time: if stretch { region.source_duration } else { region.play_duration },
        start_in_playback_time: region.play_start,
        duration_in_playback_time: region.play_duration,
        name: name.to_owned(),
    }
}

/// What `placeRegions` did to a channel's region set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegionPlan {
    pub added: Vec<u64>,
    pub removed: Vec<u64>,
    pub updated: Vec<u64>,
}

impl RegionPlan {
    /// Whether the renderers must follow (the C++ returns this: updates alone do not need a release / prepare).
    pub fn renderers_change(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

/// `placeRegions`: brings the channel's placed regions in line with `wanted` (keyed by clip uid). New clips are
/// added, moved ones updated, gone ones removed; `placed` is left holding exactly `wanted`.
pub fn plan_regions(placed: &mut BTreeMap<u64, Region>, wanted: &[Region]) -> RegionPlan {
    let mut plan = RegionPlan::default();
    let keep: BTreeSet<u64> = wanted.iter().map(|r| r.clip_uid).collect();
    for region in wanted {
        match placed.get(&region.clip_uid) {
            Some(old) if old != region => plan.updated.push(region.clip_uid),
            Some(_) => {}
            None => plan.added.push(region.clip_uid),
        }
        placed.insert(region.clip_uid, region.clone());
    }
    plan.removed = placed.keys().copied().filter(|uid| !keep.contains(uid)).collect();
    for uid in &plan.removed {
        placed.remove(uid);
    }
    plan
}

// ---------------------------------------------------------------------------------------------------------------
// Channels and documents (`sync`)

/// One ARA channel's bookkeeping in a document (the C++ `Chan`'s identity and `seen` mark).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelEntry {
    pub uid: u64,
    pub path: String,
    pub seen: bool,
}

impl ChannelEntry {
    pub fn new(uid: u64, path: impl Into<String>) -> Self {
        Self { uid, path: path.into(), seen: false }
    }
}

/// What `sync` must do to a document's channels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChannelPlan {
    /// the channel's model objects go and are made again (its sample changed)
    pub reset: Vec<u64>,
    /// a channel's model objects are made (new, or after a reset)
    pub created: Vec<u64>,
    /// the channel stays as it is
    pub kept: Vec<u64>,
    /// the channel is no longer an ARA channel (or is gone)
    pub removed: Vec<u64>,
}

/// `sync`'s channel loop for one document: `wanted` is (channel uid, sample path) in the song's channel order.
/// Entries of `existing` that `wanted` does not name are removed; a changed sample path resets the entry.
pub fn plan_channels(existing: &mut BTreeMap<u64, ChannelEntry>, wanted: &[(u64, String)]) -> ChannelPlan {
    for entry in existing.values_mut() {
        entry.seen = false;
    }
    let mut plan = ChannelPlan::default();
    for (uid, path) in wanted {
        match existing.get_mut(uid) {
            Some(entry) if entry.path != *path => {
                plan.reset.push(*uid);
                plan.created.push(*uid);
                *entry = ChannelEntry { uid: *uid, path: path.clone(), seen: true };
            }
            Some(entry) => {
                entry.seen = true;
                plan.kept.push(*uid);
            }
            None => {
                existing.insert(*uid, ChannelEntry { uid: *uid, path: path.clone(), seen: true });
                plan.created.push(*uid);
            }
        }
    }
    plan.removed = existing.values().filter(|e| !e.seen).map(|e| e.uid).collect();
    for uid in &plan.removed {
        existing.remove(uid);
    }
    plan
}

/// `sync`'s grouping: the ARA channels by plugin id, in channel order, leaving out the plugins that already failed
/// to load (they are asked again only when the plugin list changes).
pub fn ara_channels_by_plugin(song: &Song, failed: impl Fn(&str) -> bool) -> BTreeMap<String, Vec<i32>> {
    let mut out = BTreeMap::new();
    for i in 0..song.channels.size() as i32 {
        if is_ara_channel(song, i) {
            let channel = &song.channels.vec()[i as usize];
            if !failed(&channel.ara.plugin_id) {
                out.entry(channel.ara.plugin_id.clone()).or_insert_with(Vec::new).push(i);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The bound instance's play head and rendering (`AraPlayHead` / `AraInstrument`)

/// What `AraPlayHead::getPosition` rewrites in the song's position info when the tempo moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayheadTime {
    pub seconds: f64,
    /// `(int64) llround (seconds * sampleRate)` in the C++
    pub samples: i64,
}

/// `AraPlayHead::getPosition`: the song's info stands unless it has a ppq position and the binding's time map is
/// not constant; then the seconds come from the tempo map (`quarters * ppq` ticks) and the samples from them.
/// None: the song's info is handed back unchanged.
pub fn playhead_time(ppq_position: Option<f64>, map: Option<&TimeMap>, sample_rate: f64) -> Option<PlayheadTime> {
    let quarters = ppq_position?;
    let map = map.filter(|m| !m.constant())?;
    let seconds = map.seconds_at(quarters * PPQ as f64);
    Some(PlayheadTime { seconds, samples: (seconds * sample_rate).round() as i64 })
}

/// `AraInstrument::idle`: rendered only while the song plays or its editor is open (a stopped song with ARA
/// channels costs no plugin calls).
pub fn instrument_idle(playing: bool, editor_open: bool) -> bool {
    !playing && !editor_open
}

/// `AraInstrument::render`'s guards: nothing renders for an empty block, a crashed binding, a callback lock held
/// elsewhere, or a binding not prepared for playback (its regions are changing: silent for this block).
pub fn render_block_allowed(frames: i32, crashed: bool, callback_lock_held: bool, ready: bool) -> bool {
    frames > 0 && !crashed && !callback_lock_held && ready
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{Clip, ClipKind, ChannelDef, InstrumentKind};

    // tests/Ara190kxTests.inc's song (the model mapping itself is tested in lynx-plugin-c)
    fn song_with_clips() -> Song {
        let mut s = Song::default();
        s.bpm = 120.0;
        s.channels.push(ChannelDef {
            instrument: InstrumentKind::AudioClip,
            sample_path: "vocal.wav".to_owned(),
            uid: 77,
            ara: lynx_core::song::AraLink { plugin_id: "VST3-Melodyne-1234".to_owned(), plugin_name: "Melodyne".to_owned() },
            ..ChannelDef::default()
        });
        let mut plain = s.channels.vec()[0].clone();
        plain.uid = 78;
        plain.ara = Default::default();
        s.channels.push(plain);
        s.playlist.push(Clip { kind: ClipKind::Audio, channel: 0, start: 0, length: 1920, uid: 1, ..Clip::default() });
        s
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        for (raw, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(raw), text);
            assert_eq!(base64_decode(text).unwrap(), raw);
        }
        let binary: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&binary)).unwrap(), binary);
        // whitespace is skipped, an unknown character fails
        assert_eq!(base64_decode("Zm9v\n YmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("Zm9v!"), None);
    }

    #[test]
    fn a_pending_archive_is_restored_once_with_the_plugin_id_as_fallback() {
        let saved = AraDocumentArchive {
            plugin_id: "VST3-Melodyne-1234".to_owned(),
            archive: base64_encode(b"melodyne edits"),
            archive_id: String::new(),
        };
        let restore = archive_restore(&saved, "plugin-archive-id").unwrap();
        assert_eq!(restore.data, b"melodyne edits");
        assert_eq!(restore.archive_id, "plugin-archive-id");
        let with_id = AraDocumentArchive { archive_id: "saved-id".to_owned(), ..saved.clone() };
        assert_eq!(archive_restore(&with_id, "plugin-archive-id").unwrap().archive_id, "saved-id");
        let bad = AraDocumentArchive { archive: "!!".to_owned(), ..saved };
        assert!(archive_restore(&bad, "x").is_none());
    }

    #[test]
    fn pending_archives_keep_the_newest_and_only_unmade_documents() {
        let doc = |id: &str, archive: &str| AraDocumentArchive {
            plugin_id: id.to_owned(),
            archive: archive.to_owned(),
            archive_id: String::new(),
        };
        let mut pending = Vec::new();
        merge_pending_archives(&mut pending, &[doc("a", "a1"), doc("b", "b1")], |_| false);
        assert_eq!(pending, vec![doc("a", "a1"), doc("b", "b1")]);
        // a newer project's archive of "a" replaces it; a made document's archive is not pending
        merge_pending_archives(&mut pending, &[doc("a", "a2"), doc("c", "c2")], |id| id == "c");
        assert_eq!(pending, vec![doc("a", "a2"), doc("b", "b1")]);
        // archives(): the made documents' archives, then the pending ones they do not cover
        let stored = vec![doc("b", "stored-b")];
        assert_eq!(archives_with_pending(stored, &pending), vec![doc("b", "stored-b"), doc("a", "a2")]);
    }

    #[test]
    fn region_props_stretch_only_when_the_clip_and_the_plugin_do() {
        let region = Region {
            clip_uid: 5,
            clip_index: 0,
            play_start: 5.0,
            play_duration: 1.0,
            source_start: 0.0,
            source_duration: 0.5,
        };
        let stretched = region_props(&region, true, "voice");
        assert_eq!(stretched.transformation_flags, TRANSFORMATION_TIMESTRETCH);
        assert_eq!(stretched.duration_in_modification_time, 0.5);
        assert_eq!(stretched.duration_in_playback_time, 1.0);
        assert_eq!(stretched.start_in_playback_time, 5.0);
        assert_eq!(stretched.name, "voice");
        // the plugin cannot time-stretch: it gets the timeline duration, no changes
        let plain = region_props(&region, false, "voice");
        assert_eq!(plain.transformation_flags, TRANSFORMATION_NO_CHANGES);
        assert_eq!(plain.duration_in_modification_time, 1.0);
        // an unstretched clip is never a transformation
        let even = Region { play_duration: 0.5, ..region };
        assert_eq!(region_props(&even, true, "voice").transformation_flags, TRANSFORMATION_NO_CHANGES);
    }

    #[test]
    fn placing_regions_adds_updates_and_removes() {
        let region = |uid: u64, start: f64| Region { clip_uid: uid, play_start: start, ..Region::default() };
        let mut placed = BTreeMap::new();
        let plan = plan_regions(&mut placed, &[region(1, 0.0), region(2, 2.0)]);
        assert_eq!((plan.added.clone(), plan.removed.clone()), (vec![1, 2], vec![]));
        assert!(plan.renderers_change());
        // 1 moved, 2 stayed, 3 is new, 4... only 1 and 3 matter: 3 added, 1 updated
        let plan = plan_regions(&mut placed, &[region(1, 0.5), region(2, 2.0), region(3, 4.0)]);
        assert_eq!(plan.added, vec![3]);
        assert_eq!(plan.updated, vec![1]);
        assert!(plan.removed.is_empty());
        assert!(plan.renderers_change());
        // 2 is gone
        let plan = plan_regions(&mut placed, &[region(1, 0.5), region(3, 4.0)]);
        assert_eq!(plan.removed, vec![2]);
        assert!(plan.added.is_empty() && plan.updated.is_empty());
        assert_eq!(placed.keys().copied().collect::<Vec<_>>(), vec![1, 3]);
        // an update alone does not make the renderers follow
        let plan = plan_regions(&mut placed, &[region(1, 0.75), region(3, 4.0)]);
        assert_eq!(plan.updated, vec![1]);
        assert!(!plan.renderers_change());
        // no regions wanted: everything goes, and the renderers follow
        let plan = plan_regions(&mut placed, &[]);
        assert_eq!(plan.removed, vec![1, 3]);
        assert!(plan.renderers_change());
        assert!(placed.is_empty());
        // a clip uid twice in one wanted list is added once and ends with the last value
        let plan = plan_regions(&mut placed, &[region(9, 0.0), region(9, 1.5)]);
        assert_eq!(plan.added, vec![9]);
        assert_eq!(placed[&9].play_start, 1.5);
    }

    #[test]
    fn channels_are_kept_created_reset_and_removed() {
        let mut existing = BTreeMap::new();
        existing.insert(1, ChannelEntry::new(1, "a.wav"));
        existing.insert(2, ChannelEntry::new(2, "b.wav"));
        let plan = plan_channels(&mut existing, &[(1, "a.wav".to_owned()), (2, "b2.wav".to_owned()), (3, "c.wav".to_owned())]);
        assert_eq!(plan.kept, vec![1]);
        assert_eq!(plan.reset, vec![2]);
        assert_eq!(plan.created, vec![2, 3]);
        assert!(plan.removed.is_empty());
        assert_eq!(existing.len(), 3);
        // 1 and 3 are gone from the song
        let plan = plan_channels(&mut existing, &[(2, "b2.wav".to_owned())]);
        assert_eq!(plan.removed, vec![1, 3]);
        assert_eq!(plan.kept, vec![2]);
        assert_eq!(existing.len(), 1);
        // no channels wanted at all: everything is removed
        let plan = plan_channels(&mut existing, &[]);
        assert_eq!(plan.removed, vec![2]);
        assert!(plan.kept.is_empty() && plan.created.is_empty());
        assert!(existing.is_empty());
    }

    #[test]
    fn ara_channels_group_by_plugin_and_skip_failed_ones() {
        let song = song_with_clips();
        let by = ara_channels_by_plugin(&song, |_| false);
        assert_eq!(by.get("VST3-Melodyne-1234").unwrap(), &vec![0]);
        assert_eq!(by.len(), 1);
        assert!(ara_channels_by_plugin(&song, |id| id == "VST3-Melodyne-1234").is_empty());
        // a channel that is not an audio clip channel is not grouped
        let mut other = song.clone();
        other.channels.edit()[0].instrument = InstrumentKind::Plugin;
        assert!(ara_channels_by_plugin(&other, |_| false).is_empty());
        // a song with no channels groups nothing
        assert!(ara_channels_by_plugin(&Song::default(), |_| false).is_empty());
    }

    #[test]
    fn the_playhead_takes_the_tempo_maps_seconds_only_when_it_moves() {
        // a tempo change after 2 beats: 1 s for the first two beats, then 3 s for the next two
        let moving = TimeMap { ticks: vec![0.0, 1920.0, 3840.0], seconds: vec![0.0, 1.0, 4.0] };
        let t = playhead_time(Some(2.0), Some(&moving), 44_100.0).unwrap();
        assert_eq!(t, PlayheadTime { seconds: 1.0, samples: 44_100 });
        // 3 beats: halfway through the slower stretch
        let t = playhead_time(Some(3.0), Some(&moving), 48_000.0).unwrap();
        assert_eq!(t, PlayheadTime { seconds: 2.5, samples: 120_000 });
        // no ppq position, no map, or a constant map: the song's info stands unchanged
        assert_eq!(playhead_time(None, Some(&moving), 44_100.0), None);
        assert_eq!(playhead_time(Some(2.0), None, 44_100.0), None);
        let constant = TimeMap { ticks: vec![0.0, 3840.0], seconds: vec![0.0, 2.0] };
        assert_eq!(playhead_time(Some(2.0), Some(&constant), 44_100.0), None);
        // an empty map is constant too: the song's info stands
        assert_eq!(playhead_time(Some(2.0), Some(&TimeMap::default()), 44_100.0), None);
        // samples round half away from zero, like `llround`: 2.5 s at 44101 Hz is 110252.5 -> 110253
        let t = playhead_time(Some(3.0), Some(&moving), 44_101.0).unwrap();
        assert_eq!(t.samples, 110_253);
    }

    #[test]
    fn an_ara_instrument_renders_only_while_playing_or_open_and_ready() {
        assert!(instrument_idle(false, false));
        assert!(!instrument_idle(true, false));
        assert!(!instrument_idle(false, true));
        assert!(!instrument_idle(true, true));

        assert!(render_block_allowed(256, false, false, true));
        assert!(!render_block_allowed(0, false, false, true));
        assert!(!render_block_allowed(-1, false, false, true));
        assert!(!render_block_allowed(256, true, false, true)); // crashed binding
        assert!(!render_block_allowed(256, false, true, true)); // callback lock held (regions changing)
        assert!(!render_block_allowed(256, false, false, false)); // not prepared
    }

    #[test]
    fn base64_padding_ends_a_block_and_junk_fails() {
        // the trailing bits of the last group before '=' are padding and are dropped
        assert_eq!(base64_decode("Zh==").unwrap(), b"f");
        assert_eq!(base64_decode("Zm8=").unwrap(), b"fo");
        // a block after the padding starts over (the C++ keeps decoding)
        assert_eq!(base64_decode("Zg==Zg==").unwrap(), b"ff");
        // whitespace anywhere is skipped, even alone
        assert_eq!(base64_decode(" Z m 9 v \n").unwrap(), b"foo");
        assert_eq!(base64_decode(" \t\r\n").unwrap(), Vec::<u8>::new());
        // an unknown character fails the whole decode, before or after valid data
        assert_eq!(base64_decode("!Zm9v"), None);
        assert_eq!(base64_decode("Zm9v!"), None);
        // empty text is an empty archive, not a failure
        assert_eq!(base64_decode("").unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn an_empty_saved_archive_restores_as_empty_edits() {
        let empty = AraDocumentArchive { plugin_id: "p".to_owned(), archive: String::new(), archive_id: String::new() };
        let restore = archive_restore(&empty, "own-id").unwrap();
        assert_eq!(restore.data, Vec::<u8>::new());
        assert_eq!(restore.archive_id, "own-id");
    }

    #[test]
    fn pending_archives_take_the_last_of_one_plugin_and_leave_unmentioned_ones() {
        let doc = |id: &str, archive: &str| AraDocumentArchive {
            plugin_id: id.to_owned(),
            archive: archive.to_owned(),
            archive_id: String::new(),
        };
        let mut pending = vec![doc("a", "old"), doc("keep", "k")];
        // the same plugin twice in one project: each replaces the earlier, so the last wins
        merge_pending_archives(&mut pending, &[doc("a", "new1"), doc("a", "new2")], |_| false);
        assert_eq!(pending, vec![doc("a", "new2"), doc("keep", "k")]);
        // a made document's archive never touches pending; one not mentioned stays
        merge_pending_archives(&mut pending, &[doc("a", "ignored")], |id| id == "a");
        assert_eq!(pending, vec![doc("a", "new2"), doc("keep", "k")]);
    }

    #[test]
    fn saved_archives_come_first_and_cover_their_pending_ones() {
        let doc = |id: &str, archive: &str| AraDocumentArchive {
            plugin_id: id.to_owned(),
            archive: archive.to_owned(),
            archive_id: String::new(),
        };
        let stored = vec![doc("b", "stored-b"), doc("a", "stored-a")];
        let pending = vec![doc("a", "pending-a"), doc("c", "pending-c"), doc("b", "pending-b")];
        // the document's own archive wins over the project's pending one, order kept
        assert_eq!(
            archives_with_pending(stored, &pending),
            vec![doc("b", "stored-b"), doc("a", "stored-a"), doc("c", "pending-c")]
        );
        // nothing stored: the pending archives are the output
        assert_eq!(archives_with_pending(Vec::new(), &pending), pending);
    }

    #[test]
    fn a_channel_is_seen_again_on_every_pass() {
        let mut existing = BTreeMap::new();
        existing.insert(5, ChannelEntry { uid: 5, path: "a.wav".to_owned(), seen: true });
        let plan = plan_channels(&mut existing, &[(5, "a.wav".to_owned()), (6, "a.wav".to_owned())]);
        assert_eq!(plan.kept, vec![5]);
        assert_eq!(plan.created, vec![6]);
        // a channel seen on the last pass but not wanted now is removed: the mark resets each pass
        let plan = plan_channels(&mut existing, &[(6, "a.wav".to_owned())]);
        assert_eq!(plan.removed, vec![5]);
        assert_eq!(plan.kept, vec![6]);
        assert!(existing[&6].seen);
        // an empty wanted list empties the map
        let plan = plan_channels(&mut existing, &[]);
        assert_eq!(plan.removed, vec![6]);
        assert!(existing.is_empty());
    }

    #[test]
    fn ara_channels_group_in_order_and_skip_only_failed_plugins() {
        let mut song = song_with_clips(); // channel 0: Melodyne, channel 1: no ARA
        let mut second = song.channels.vec()[0].clone();
        second.uid = 79;
        song.channels.push(second); // channel 2: Melodyne again
        let mut other = song.channels.vec()[0].clone();
        other.uid = 80;
        other.ara.plugin_id = "VST3-Other".to_owned();
        song.channels.push(other); // channel 3: another plugin

        let by = ara_channels_by_plugin(&song, |_| false);
        assert_eq!(by.get("VST3-Melodyne-1234").unwrap(), &vec![0, 2]);
        assert_eq!(by.get("VST3-Other").unwrap(), &vec![3]);

        // only the failed plugin is left out, the others are still grouped
        let by = ara_channels_by_plugin(&song, |id| id == "VST3-Other");
        assert_eq!(by.len(), 1);
        assert_eq!(by.get("VST3-Melodyne-1234").unwrap(), &vec![0, 2]);
    }

    #[test]
    fn the_playhead_rounds_like_llround_and_handles_zero() {
        let moving = TimeMap { ticks: vec![0.0, 1920.0, 3840.0], seconds: vec![0.0, 1.0, 4.0] };
        // ppq 0 is the map's first point, not None
        let t = playhead_time(Some(0.0), Some(&moving), 44_100.0).unwrap();
        assert_eq!(t, PlayheadTime { seconds: 0.0, samples: 0 });
        // half a sample rounds away from zero: 1.0 s at 0.5 Hz is 0.5 -> 1
        assert_eq!(playhead_time(Some(2.0), Some(&moving), 0.5).unwrap().samples, 1);
        // a zero sample rate has no samples, but the seconds are still the map's
        let t = playhead_time(Some(2.0), Some(&moving), 0.0).unwrap();
        assert_eq!(t, PlayheadTime { seconds: 1.0, samples: 0 });
        // a fractional ppq is a fractional position in the map
        let t = playhead_time(Some(0.5), Some(&moving), 44_100.0).unwrap();
        assert_eq!(t.seconds, 0.25);
    }

    #[test]
    fn render_guards_all_hold_at_once() {
        assert!(render_block_allowed(1, false, false, true));
        assert!(!render_block_allowed(0, false, false, false));
        // every guard is needed: clear one at a time and the block is refused
        for bad in [(0, false, false, true), (256, true, false, true), (256, false, true, true), (256, false, false, false)] {
            assert!(!render_block_allowed(bad.0, bad.1, bad.2, bad.3));
        }
        assert!(!render_block_allowed(256, true, true, false));
    }

    #[test]
    fn random_base64_round_trips() {
        let mut rng = crate::test_rng::Rng::new(0x5eed_1);
        for _ in 0..200 {
            let len = rng.below(65);
            let data: Vec<u8> = (0..len).map(|_| rng.below(256) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&data)).unwrap(), data);
        }
    }

    #[test]
    fn random_region_plans_keep_their_invariants() {
        let mut rng = crate::test_rng::Rng::new(0x5eed_2);
        let mut placed: BTreeMap<u64, Region> = BTreeMap::new();
        for _ in 0..300 {
            // a wanted list with unique clip uids, as `regionsOf` yields them
            let mut wanted: Vec<Region> = Vec::new();
            for uid in 1..=6u64 {
                if rng.below(2) == 0 {
                    wanted.push(Region { clip_uid: uid, play_start: rng.below(4) as f64, ..Region::default() });
                }
            }
            let before: BTreeSet<u64> = placed.keys().copied().collect();
            let plan = plan_regions(&mut placed, &wanted);
            let want: BTreeSet<u64> = wanted.iter().map(|r| r.clip_uid).collect();
            // placed holds exactly the wanted regions, with the wanted values
            assert_eq!(placed.keys().copied().collect::<BTreeSet<u64>>(), want);
            for r in &wanted {
                assert_eq!(&placed[&r.clip_uid], r);
            }
            let (added, removed, updated): (BTreeSet<u64>, BTreeSet<u64>, BTreeSet<u64>) = (
                plan.added.iter().copied().collect(),
                plan.removed.iter().copied().collect(),
                plan.updated.iter().copied().collect(),
            );
            assert_eq!(added.len(), plan.added.len());
            assert_eq!(removed.len(), plan.removed.len());
            assert_eq!(updated.len(), plan.updated.len());
            assert!(added.is_disjoint(&removed) && added.is_disjoint(&updated) && removed.is_disjoint(&updated));
            assert_eq!(added, want.difference(&before).copied().collect(), "added");
            assert_eq!(removed, before.difference(&want).copied().collect(), "removed");
            assert_eq!(plan.renderers_change(), !added.is_empty() || !removed.is_empty());
            for uid in &updated {
                assert!(before.contains(uid) && want.contains(uid), "updated must be in both sets");
            }
        }
    }

    #[test]
    fn random_channel_plans_and_pendings_keep_their_invariants() {
        let mut rng = crate::test_rng::Rng::new(0x5eed_3);
        let mut existing: BTreeMap<u64, ChannelEntry> = BTreeMap::new();
        let paths = ["a.wav", "b.wav", "c.wav"];
        for _ in 0..300 {
            let mut wanted: Vec<(u64, String)> = Vec::new();
            for uid in 1..=4u64 {
                if rng.below(2) == 0 {
                    wanted.push((uid, paths[rng.below(paths.len())].to_owned()));
                }
            }
            let before: BTreeMap<u64, String> = existing.iter().map(|(uid, e)| (*uid, e.path.clone())).collect();
            let plan = plan_channels(&mut existing, &wanted);
            let want: BTreeMap<u64, String> = wanted.iter().cloned().collect();
            assert_eq!(existing.len(), want.len());
            for (uid, path) in &want {
                assert_eq!(existing[uid].path, *path);
                assert!(existing[uid].seen);
            }
            let disjoint = |a: &[u64], b: &[u64]| a.iter().all(|x| !b.contains(x));
            assert!(disjoint(&plan.kept, &plan.created) && disjoint(&plan.kept, &plan.removed) && disjoint(&plan.created, &plan.removed));
            // a reset channel is both created again and was there before, so count every created one
            assert_eq!(plan.kept.len() + plan.created.len(), want.len(), "kept + created covers wanted");
            for uid in &plan.reset {
                assert!(plan.created.contains(uid), "a reset channel is created again");
                assert_ne!(before[uid], want[uid], "a reset channel changed its sample path");
            }
            assert_eq!(
                plan.removed.iter().copied().collect::<BTreeSet<u64>>(),
                before.keys().copied().filter(|u| !want.contains_key(u)).collect::<BTreeSet<u64>>(),
                "removed"
            );
        }

        // pending archives: starting from empty, merges keep plugin ids unique, and the
        // archives a project would save never list a plugin twice
        let doc = |id: &str, arc: &str| AraDocumentArchive {
            plugin_id: id.to_owned(),
            archive: arc.to_owned(),
            archive_id: String::new(),
        };
        let mut pending: Vec<AraDocumentArchive> = Vec::new();
        let plugins = ["p1", "p2", "p3"];
        for round in 0..100 {
            let incoming: Vec<AraDocumentArchive> =
                plugins.iter().map(|p| doc(p, &format!("{p}-{round}"))).filter(|_| rng.below(2) == 0).collect();
            merge_pending_archives(&mut pending, &incoming, |id| id == "p2" && round % 3 == 0);
            let ids: Vec<&String> = pending.iter().map(|a| &a.plugin_id).collect();
            assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len(), "pending plugin ids stay unique");
            let out = archives_with_pending(Vec::new(), &pending);
            assert_eq!(out.iter().map(|a| &a.plugin_id).collect::<BTreeSet<_>>().len(), out.len(), "saved archives list no plugin twice");
            assert_eq!(out, pending, "with nothing stored, the pending archives are the output");
        }
    }
}
