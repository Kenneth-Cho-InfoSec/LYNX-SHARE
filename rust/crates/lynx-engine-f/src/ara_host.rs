//! Port of `src/engine/AraHost.cpp`: ARA 2 hosting. The ARA SDK (Celemony's model objects, the host-side
//! interfaces, JUCE's `ARAHostDocumentController` and plugin-instance binding) is the SDK boundary. This module
//! ports the host's own decisions from `sync` and the model mapping:
//!
//! - which channels belong to which plugin's document ([`sync_plan`]), and which archives are still pending;
//! - the region set of a channel: what is added, removed or only moved ([`region_diff`]);
//! - a playback region's ARA properties ([`region_props`]);
//! - the document / channel cleanup of a sync ([`channels_to_remove`], [`documents_to_close`]);
//! - the ARA plugin list, by name ([`sort_plugins_by_name`], [`is_ara`]).
//!
//! `ara::regionsOf` (the clips of a channel as regions) is `lynx-plugin-c`'s `ara_regions`; it is an input here.

use std::collections::{BTreeMap, BTreeSet};

use lynx_core::song::{AraDocumentArchive, ChannelDef, InstrumentKind};

/// `isAra`: a VST3 with an ARA main factory, as the scan found it.
pub fn is_ara(has_ara_extension: bool, ara_available: bool) -> bool {
    ara_available && has_ara_extension
}

/// A channel an ARA plugin edits: an audio clip channel with an ARA plugin.
pub fn is_ara_channel(channel: &ChannelDef) -> bool {
    channel.instrument == InstrumentKind::AudioClip && channel.ara.active()
}

/// JUCE's `compareNatural`: digit runs compare by value (so "Synth 2" comes before "Synth 10").
pub fn compare_natural(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < ab.len() && j < bb.len() {
        if ab[i].is_ascii_digit() && bb[j].is_ascii_digit() {
            let si = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let sj = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }
            let na = a[si..i].trim_start_matches('0');
            let nb = b[sj..j].trim_start_matches('0');
            let ord = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let ca = ab[i].to_ascii_lowercase();
            let cb = bb[j].to_ascii_lowercase();
            if ca != cb {
                return ca.cmp(&cb);
            }
            i += 1;
            j += 1;
        }
    }
    (ab.len() - i).cmp(&(bb.len() - j))
}

/// `araPlugins`: sorted by name.
pub fn sort_plugins_by_name<T>(plugins: &mut [(String, T)]) {
    plugins.sort_by(|a, b| compare_natural(&a.0, &b.0));
}

/// The ARA channels by plugin id (skip the plugins the host already failed on).
pub fn sync_plan(channels: &[ChannelDef], failed: &BTreeSet<String>) -> BTreeMap<String, Vec<usize>> {
    let mut by_plugin: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, channel) in channels.iter().enumerate() {
        if is_ara_channel(channel) && !failed.contains(&channel.ara.plugin_id) {
            by_plugin.entry(channel.ara.plugin_id.clone()).or_default().push(i);
        }
    }
    by_plugin
}

/// The archives of documents not made yet (a project just opened): an existing pending entry is replaced.
pub fn pending_archives(documents: &[AraDocumentArchive], made: &BTreeSet<String>, pending: &mut Vec<AraDocumentArchive>) {
    for a in documents {
        if made.contains(&a.plugin_id) {
            continue;
        }
        if let Some(existing) = pending.iter_mut().find(|p| p.plugin_id == a.plugin_id) {
            *existing = a.clone();
        } else {
            pending.push(a.clone());
        }
    }
}

/// The archive pending for a plugin, taken when its document is made.
pub fn take_pending_archive(pending: &mut Vec<AraDocumentArchive>, plugin_id: &str) -> Option<AraDocumentArchive> {
    let index = pending.iter().position(|p| p.plugin_id == plugin_id)?;
    Some(pending.remove(index))
}

/// One playback region: where a clip plays on the timeline and which part of the sample it plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    pub clip_uid: u64,
    pub clip_index: i32,
    pub play_start: f64,
    pub play_duration: f64,
    pub source_start: f64,
    pub source_duration: f64,
}

impl Region {
    pub fn stretched(&self) -> bool {
        (self.play_duration - self.source_duration).abs() > 1.0e-9
    }
}

/// `regionProps`: the ARA properties of a playback region.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackRegionProperties {
    pub transformation_flags: u32,
    pub start_in_modification_time: f64,
    pub duration_in_modification_time: f64,
    pub start_in_playback_time: f64,
    pub duration_in_playback_time: f64,
    pub name: String,
}

/// `kARAPlaybackTransformationTimestretch` / `kARAPlaybackTransformationNoChanges`.
pub const TRANSFORMATION_TIMESTRETCH: u32 = 2;
pub const TRANSFORMATION_NO_CHANGES: u32 = 0;

pub fn region_props(r: &Region, stretch_ok: bool, name: &str) -> PlaybackRegionProperties {
    let stretch = r.stretched() && stretch_ok;
    PlaybackRegionProperties {
        transformation_flags: if stretch { TRANSFORMATION_TIMESTRETCH } else { TRANSFORMATION_NO_CHANGES },
        start_in_modification_time: r.source_start,
        duration_in_modification_time: if stretch { r.source_duration } else { r.play_duration },
        start_in_playback_time: r.play_start,
        duration_in_playback_time: r.play_duration,
        name: name.to_string(),
    }
}

/// What a channel's region set changed by (`placeRegions`): the renderers follow only added / removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegionDiff {
    pub added: Vec<u64>,
    pub removed: Vec<u64>,
    pub changed: Vec<u64>,
}

impl RegionDiff {
    pub fn needs_rebind(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }
}

/// The regions of a channel as `wanted`; updates `placed` to it.
pub fn region_diff(placed: &mut BTreeMap<u64, Region>, wanted: &[Region]) -> RegionDiff {
    let mut diff = RegionDiff::default();
    let mut keep = BTreeSet::new();
    for r in wanted {
        keep.insert(r.clip_uid);
        match placed.get(&r.clip_uid) {
            Some(old) if old != r => diff.changed.push(r.clip_uid),
            Some(_) => {}
            None => diff.added.push(r.clip_uid),
        }
        placed.insert(r.clip_uid, r.clone());
    }
    diff.removed = placed.keys().copied().filter(|uid| !keep.contains(uid)).collect();
    for uid in &diff.removed {
        placed.remove(uid);
    }
    diff
}

/// The channels a sync must drop: not seen this time (no longer an ARA channel, or gone).
pub fn channels_to_remove(seen: &BTreeMap<u64, bool>) -> Vec<u64> {
    seen.iter().filter(|(_, seen)| !**seen).map(|(uid, _)| *uid).collect()
}

/// The documents a sync must close: those left without channels.
pub fn documents_to_close(channels: &BTreeMap<u64, bool>) -> bool {
    channels.values().all(|seen| !*seen)
}

/// A region never reads past the sample: its source seconds are clipped to it (0 = unknown, not clipped).
pub fn clip_to_sample(region: &Region, source_seconds: f64) -> Region {
    if source_seconds <= 0.0 {
        return region.clone();
    }
    let mut r = region.clone();
    r.source_start = r.source_start.min(source_seconds);
    r.source_duration = r.source_duration.min(source_seconds - r.source_start);
    r
}

/// What the editor view is told to show (`ARA::ARAViewSelection`), by our ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewSelection {
    pub playback_region_uids: Vec<u64>,
    pub region_sequence_channel_uids: Vec<u64>,
}

/// `showInEditor`: the channel's regions, all of them or only the clips `clip_uids` (in region order).
pub fn selected_region_uids(regions: &BTreeMap<u64, Region>, clip_uids: &[u64]) -> Vec<u64> {
    regions.keys().copied().filter(|uid| clip_uids.is_empty() || clip_uids.contains(uid)).collect()
}

/// `showInEditor`'s selection for one channel: its regions and its one region sequence.
pub fn view_selection_for_channel(regions: &BTreeMap<u64, Region>, clip_uids: &[u64]) -> ViewSelection {
    ViewSelection { playback_region_uids: selected_region_uids(regions, clip_uids), region_sequence_channel_uids: vec![1] }
}

/// One channel's regions, for the editor selection of several channels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChannelRegions {
    pub channel_uid: u64,
    pub has_sequence: bool,
    pub regions: BTreeMap<u64, Region>,
}

/// `showChannelsInEditor`: every region of the channels, and their region sequences (a channel without one is
/// left out).
pub fn view_selection_for_channels(channels: &[ChannelRegions]) -> ViewSelection {
    let mut selection = ViewSelection::default();
    for channel in channels {
        if !channel.has_sequence {
            continue;
        }
        selection.region_sequence_channel_uids.push(channel.channel_uid);
        selection.playback_region_uids.extend(channel.regions.keys().copied());
    }
    selection
}

/// `archives`: the documents as archived now, plus the pending archives of documents not made again (a project
/// keeps what it had).
pub fn archives_with_pending(mut archives: Vec<AraDocumentArchive>, pending: &[AraDocumentArchive]) -> Vec<AraDocumentArchive> {
    for p in pending {
        if !archives.iter().any(|a| a.plugin_id == p.plugin_id) {
            archives.push(p.clone());
        }
    }
    archives
}

// ---------------------------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::AraLink;

    fn channel(uid: u64, instrument: InstrumentKind, plugin: &str) -> ChannelDef {
        let mut c = ChannelDef { uid, instrument, ..ChannelDef::default() };
        c.ara = AraLink { plugin_id: plugin.to_string(), plugin_name: plugin.to_string() };
        c
    }

    fn region(uid: u64, play: f64, source: f64) -> Region {
        Region { clip_uid: uid, clip_index: uid as i32, play_start: play, play_duration: 4.0, source_start: 1.0, source_duration: source }
    }

    #[test]
    fn only_audio_clip_channels_with_an_ara_plugin_are_ara_channels() {
        assert!(is_ara_channel(&channel(1, InstrumentKind::AudioClip, "melodyne")));
        assert!(!is_ara_channel(&channel(1, InstrumentKind::AudioClip, "")));
        assert!(!is_ara_channel(&channel(1, InstrumentKind::Sampler, "melodyne")));
        assert!(is_ara(true, true));
        assert!(!is_ara(true, false));
        assert!(!is_ara(false, true));
    }

    #[test]
    fn channels_are_grouped_by_plugin_and_failures_are_skipped() {
        let channels = vec![
            channel(1, InstrumentKind::AudioClip, "melodyne"),
            channel(2, InstrumentKind::Sampler, "melodyne"),
            channel(3, InstrumentKind::AudioClip, "melodyne"),
            channel(4, InstrumentKind::AudioClip, "revox"),
            channel(5, InstrumentKind::AudioClip, "broken"),
        ];
        let failed: BTreeSet<String> = ["broken".to_string()].into();
        let plan = sync_plan(&channels, &failed);
        assert_eq!(plan["melodyne"], vec![0, 2]);
        assert_eq!(plan["revox"], vec![3]);
        assert!(!plan.contains_key("broken"));
    }

    #[test]
    fn pending_archives_are_one_per_plugin_and_taken_when_made() {
        let documents = vec![
            AraDocumentArchive { plugin_id: "melodyne".into(), archive: "one".into(), archive_id: "A".into() },
            AraDocumentArchive { plugin_id: "melodyne".into(), archive: "two".into(), archive_id: "A".into() },
            AraDocumentArchive { plugin_id: "revox".into(), archive: "three".into(), archive_id: "B".into() },
        ];
        let made: BTreeSet<String> = ["revox".to_string()].into();
        let mut pending = vec![AraDocumentArchive { plugin_id: "melodyne".into(), archive: "old".into(), archive_id: "A".into() }];
        pending_archives(&documents, &made, &mut pending);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].archive, "two");
        assert_eq!(take_pending_archive(&mut pending, "melodyne").unwrap().archive, "two");
        assert!(pending.is_empty());
        assert!(take_pending_archive(&mut pending, "melodyne").is_none());
    }

    #[test]
    fn a_region_set_reports_added_removed_and_moved() {
        let mut placed: BTreeMap<u64, Region> = [(1, region(1, 0.0, 4.0)), (2, region(2, 4.0, 4.0))].into();
        let wanted = vec![region(2, 5.0, 4.0), region(3, 8.0, 4.0)];
        let diff = region_diff(&mut placed, &wanted);
        assert_eq!(diff.added, vec![3]);
        assert_eq!(diff.removed, vec![1]);
        assert_eq!(diff.changed, vec![2]);
        assert!(diff.needs_rebind());
        assert_eq!(placed.keys().copied().collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(placed[&2].play_start, 5.0);

        let same = region_diff(&mut placed, &wanted);
        assert_eq!(same, RegionDiff::default());
        assert!(!same.needs_rebind());
    }

    #[test]
    fn a_stretched_region_is_time_stretched_only_when_the_plugin_can() {
        let stretched = region(1, 0.0, 2.0);
        assert!(stretched.stretched());
        let ok = region_props(&stretched, true, "Vox");
        assert_eq!(ok.transformation_flags, TRANSFORMATION_TIMESTRETCH);
        assert_eq!(ok.start_in_modification_time, 1.0);
        assert_eq!(ok.duration_in_modification_time, 2.0);
        assert_eq!(ok.start_in_playback_time, 0.0);
        assert_eq!(ok.duration_in_playback_time, 4.0);
        assert_eq!(ok.name, "Vox");
        let plain = region_props(&stretched, false, "Vox");
        assert_eq!(plain.transformation_flags, TRANSFORMATION_NO_CHANGES);
        assert_eq!(plain.duration_in_modification_time, 4.0);
        let unstretched = region_props(&region(1, 0.0, 4.0), true, "Vox");
        assert_eq!(unstretched.transformation_flags, TRANSFORMATION_NO_CHANGES);
    }

    #[test]
    fn regions_are_clipped_to_the_sample() {
        let r = region(1, 0.0, 4.0);
        let clipped = clip_to_sample(&r, 3.0);
        assert_eq!(clipped.source_start, 1.0);
        assert_eq!(clipped.source_duration, 2.0);
        assert_eq!(clip_to_sample(&r, 0.0), r);
        let past = clip_to_sample(&r, 0.5);
        assert_eq!(past.source_start, 0.5);
        assert_eq!(past.source_duration, 0.0);
    }

    #[test]
    fn cleanup_drops_unseen_channels_and_empty_documents() {
        let channels: BTreeMap<u64, bool> = [(1, true), (2, false), (3, false)].into();
        assert_eq!(channels_to_remove(&channels), vec![2, 3]);
        assert!(!documents_to_close(&channels));
        let all_gone: BTreeMap<u64, bool> = [(1, false)].into();
        assert!(documents_to_close(&all_gone));
        assert!(documents_to_close(&BTreeMap::new()));
    }

    // The document / instance lifecycle is already ported in `lynx-plugin-d::ara_host`; this drives it here to
    // show the archive restore flow on a fresh document, once.
    #[derive(Default)]
    struct RecordingBackend {
        next: u64,
        restored: Vec<String>,
        documents: Vec<u64>,
        channels: usize,
        binds: usize,
        heartbeats: usize,
    }
    impl RecordingBackend {
        fn id(&mut self) -> u64 {
            self.next += 1;
            self.next
        }
    }
    impl lynx_plugin_d::ara_host::AraBackend for RecordingBackend {
        fn available(&self) -> bool {
            true
        }
        fn create_instance(&mut self, _plugin_id: &str) -> Result<u64, String> {
            Ok(self.id())
        }
        fn make_document(&mut self, _plugin_id: &str, _instance: u64) -> Result<u64, String> {
            let id = self.id();
            self.documents.push(id);
            Ok(id)
        }
        fn make_channel(&mut self, _document: u64, _channel: &ChannelDef) -> Option<u64> {
            self.channels += 1;
            Some(self.id())
        }
        fn place_regions(&mut self, _document: u64, _channel: u64, _song: &lynx_core::song::Song, _index: usize) -> Vec<u64> {
            Vec::new()
        }
        fn bind(&mut self, _document: u64, _channel: u64, _instance: u64) -> Option<u64> {
            self.binds += 1;
            Some(self.id())
        }
        fn remove_channel(&mut self, _document: u64, _channel: u64) {}
        fn remove_document(&mut self, _document: u64) {}
        fn set_timeline(&mut self, _document: u64, _song: &lynx_core::song::Song) {}
        fn restore_archive(&mut self, _document: u64, archive: &AraDocumentArchive) -> bool {
            self.restored.push(archive.plugin_id.clone());
            true
        }
        fn archive(&self, document: u64) -> AraDocumentArchive {
            AraDocumentArchive { plugin_id: format!("p{document}"), archive: "now".into(), archive_id: "id".into() }
        }
        fn analysing(&self) -> bool {
            false
        }
        fn heartbeat(&mut self) {
            self.heartbeats += 1;
        }
    }

    #[test]
    fn the_ported_document_lifecycle_restores_an_archive_once() {
        use lynx_plugin_d::ara_host::{AraHost, PluginDescription};
        let mut song = lynx_core::song::Song::default();
        let mut channel = ChannelDef { uid: 1, instrument: InstrumentKind::AudioClip, sample_path: "a.wav".into(), ..ChannelDef::default() };
        channel.ara = AraLink { plugin_id: "p1".into(), plugin_name: "One".into() };
        song.channels.assign(vec![channel]);
        song.ara_documents.push(AraDocumentArchive { plugin_id: "p1".into(), archive: "AAA".into(), archive_id: "id".into() });
        let known = vec![PluginDescription { id: "p1".into(), name: "One".into(), has_ara: true }];

        let mut host = AraHost::new(RecordingBackend::default());
        host.sync(&song, 48_000.0, &known);
        assert_eq!(host.document_count(), 1);
        assert_eq!(host.instance_count(), 1);
        assert_eq!(host.backend().restored, vec!["p1".to_string()]);
        assert_eq!(host.backend().heartbeats, 1);

        // The document is made now: the archive is not given back again.
        host.sync(&song, 48_000.0, &known);
        assert_eq!(host.backend().restored.len(), 1);

        // A document not made again keeps its archive in the saved list.
        host.reset();
        assert_eq!(host.document_count(), 0);
        assert_eq!(host.archives().len(), 0);
    }

    #[test]
    fn the_editor_selection_follows_the_channel_regions() {
        let regions: BTreeMap<u64, Region> = [(1, region(1, 0.0, 4.0)), (2, region(2, 4.0, 4.0)), (3, region(3, 8.0, 4.0))].into();
        assert_eq!(selected_region_uids(&regions, &[]), vec![1, 2, 3]);
        assert_eq!(selected_region_uids(&regions, &[3, 1]), vec![1, 3]);
        let one = view_selection_for_channel(&regions, &[2]);
        assert_eq!(one.playback_region_uids, vec![2]);
        assert_eq!(one.region_sequence_channel_uids, vec![1]);

        let channels = vec![
            ChannelRegions { channel_uid: 10, has_sequence: true, regions: regions.clone() },
            ChannelRegions { channel_uid: 11, has_sequence: false, regions: BTreeMap::new() },
            ChannelRegions { channel_uid: 12, has_sequence: true, regions: [(9, region(9, 0.0, 1.0))].into() },
        ];
        let all = view_selection_for_channels(&channels);
        assert_eq!(all.region_sequence_channel_uids, vec![10, 12]);
        assert_eq!(all.playback_region_uids, vec![1, 2, 3, 9]);
    }

    #[test]
    fn a_pending_archive_is_kept_when_its_document_was_not_made_again() {
        let now = vec![AraDocumentArchive { plugin_id: "a".into(), archive: "new".into(), archive_id: "A".into() }];
        let pending = vec![
            AraDocumentArchive { plugin_id: "a".into(), archive: "old".into(), archive_id: "A".into() },
            AraDocumentArchive { plugin_id: "b".into(), archive: "kept".into(), archive_id: "B".into() },
        ];
        let out = archives_with_pending(now, &pending);
        assert_eq!(out.len(), 2);
        assert_eq!(out.iter().find(|a| a.plugin_id == "a").unwrap().archive, "new");
        assert_eq!(out.iter().find(|a| a.plugin_id == "b").unwrap().archive, "kept");
    }

    #[test]
    fn plugin_names_sort_naturally() {
        let mut plugins = vec![
            ("Synth 10".to_string(), 10),
            ("synth 2".to_string(), 2),
            ("Alpha".to_string(), 0),
            ("Synth 1".to_string(), 1),
        ];
        sort_plugins_by_name(&mut plugins);
        assert_eq!(plugins.iter().map(|p| p.1).collect::<Vec<_>>(), vec![0, 1, 2, 10]);
        assert_eq!(compare_natural("a02", "a2"), std::cmp::Ordering::Equal);
    }
}
