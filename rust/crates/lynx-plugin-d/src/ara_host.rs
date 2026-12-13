//! Port of the host side of `src/engine/AraHost.{h,cpp}` (round 190kx) behind traits: the ARA SDK objects, JUCE's
//! document controller and the plugin instances are the backend; this module keeps the model decisions sync() makes.
//!
//! One document per ARA plugin, one bound instance per ARA channel. `sync` brings the documents in line with the song
//! (creates what is new, updates what moved, removes what went), hands the song's archived document back to a fresh
//! document, and places each channel's playback regions. A backend without the ARA SDK reports `available() == false`
//! and nothing is hosted. Message thread only.

use crate::plugin_folders::natural_compare;
use lynx_core::song::{AraDocumentArchive, ChannelDef, InstrumentKind, Song};
use std::collections::{BTreeMap, BTreeSet};

/// A plugin of the host's list, as much as ARA needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginDescription {
    pub id: String,
    pub name: String,
    pub has_ara: bool,
}

/// The ARA SDK and JUCE objects, as one backend.
///
/// Ids are the backend's own (document, instance, channel, instrument); the host only stores them.
pub trait AraBackend {
    /// This build hosts ARA (it was compiled with the ARA SDK).
    fn available(&self) -> bool;

    /// A plugin instance of the document's plugin; Err says why.
    fn create_instance(&mut self, plugin_id: &str) -> Result<u64, String>;
    /// The document controller for that plugin, holding `instance` (the first one).
    fn make_document(&mut self, plugin_id: &str, instance: u64) -> Result<u64, String>;
    /// The document's model objects for a channel; None when its sample is not loaded, else the channel id.
    fn make_channel(&mut self, document: u64, channel: &ChannelDef) -> Option<u64>;
    /// The playback regions of `channel_index` in the document's model; the region ids placed.
    fn place_regions(&mut self, document: u64, channel: u64, song: &Song, channel_index: usize) -> Vec<u64>;
    /// Binds `instance` to the channel's renderers; the instrument id the rack plays.
    fn bind(&mut self, document: u64, channel: u64, instance: u64) -> Option<u64>;
    /// Removes a channel's model objects and its regions.
    fn remove_channel(&mut self, document: u64, channel: u64);
    /// Removes the document controller (and everything left in it).
    fn remove_document(&mut self, document: u64);
    /// The song's tempo map and meter for the document.
    fn set_timeline(&mut self, document: u64, song: &Song);
    /// Gives the plugin back its archived objects; false when the archive could not be read.
    fn restore_archive(&mut self, document: u64, archive: &AraDocumentArchive) -> bool;
    /// The document as the plugin archives it now.
    fn archive(&self, document: u64) -> AraDocumentArchive;
    /// Whether the plugin is still analysing audio.
    fn analysing(&self) -> bool;
    /// One heartbeat of the message thread (JUCE's timer): false when the backend stops it.
    fn heartbeat(&mut self);
}

/// One ARA channel's model objects.
#[derive(Clone, Debug)]
struct Chan {
    id: u64,
    path: String,
    binding: Option<u64>,
    instrument: Option<u64>,
    regions: Vec<u64>,
    seen: bool,
}

/// One plugin's document.
#[derive(Clone, Debug)]
struct Doc {
    id: u64,
    channels: BTreeMap<u64, Chan>,
}

/// The host: what sync decided. `B` is the ARA backend.
pub struct AraHost<B: AraBackend> {
    backend: B,
    docs: BTreeMap<String, Doc>,
    failed: BTreeSet<String>,
    pending_archives: Vec<AraDocumentArchive>,
    sample_rate: f64,
    error: String,
    /// which clips the editor was told to show, by channel uid
    editor_selection: BTreeMap<u64, Vec<u64>>,
}

/// A channel edited in an ARA plugin (`AraRegions.h`'s `isAraChannel`).
pub fn is_ara_channel(song: &Song, channel: usize) -> bool {
    song.channels
        .vec()
        .get(channel)
        .is_some_and(|c| c.instrument == InstrumentKind::AudioClip && c.ara.active())
}

pub fn any_ara_channel(song: &Song) -> bool {
    song.channels.vec().iter().any(|c| c.instrument == InstrumentKind::AudioClip && c.ara.active())
}

/// `PluginDescription` has an ARA extension.
pub fn is_ara(description: &PluginDescription) -> bool {
    description.has_ara
}

impl<B: AraBackend> AraHost<B> {
    pub fn new(backend: B) -> Self {
        Self { backend, docs: BTreeMap::new(), failed: BTreeSet::new(), pending_archives: Vec::new(), sample_rate: 0.0, error: String::new(), editor_selection: BTreeMap::new() }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn available(&self) -> bool {
        self.backend.available()
    }

    /// The ARA plugins of the list, by name (natural order).
    pub fn ara_plugins(plugins: &[PluginDescription]) -> Vec<PluginDescription> {
        let mut out: Vec<PluginDescription> = plugins.iter().filter(|d| is_ara(d)).cloned().collect();
        out.sort_by(|a, b| natural_compare(&a.name, &b.name));
        out
    }

    /// A new project: every document and instance goes.
    pub fn reset(&mut self) {
        for doc in std::mem::take(&mut self.docs).into_values() {
            self.backend.remove_document(doc.id);
        }
        self.failed.clear();
        self.pending_archives.clear();
    }

    /// Brings the documents in line with `song`.
    pub fn sync(&mut self, song: &Song, sample_rate: f64, known_plugins: &[PluginDescription]) {
        if sample_rate > 0.0 {
            self.sample_rate = sample_rate;
        }
        // the archives of documents not made yet (a project just opened); a made document keeps its own state
        for a in &song.ara_documents {
            if !self.docs.contains_key(&a.plugin_id) {
                if let Some(slot) = self.pending_archives.iter_mut().find(|p| p.plugin_id == a.plugin_id) {
                    *slot = a.clone();
                } else {
                    self.pending_archives.push(a.clone());
                }
            }
        }
        for doc in self.docs.values_mut() {
            for c in doc.channels.values_mut() {
                c.seen = false;
            }
        }

        // the ARA channels by plugin
        let mut by_plugin: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for i in 0..song.channels.vec().len() {
            let def = &song.channels.vec()[i];
            if is_ara_channel(song, i) && !self.failed.contains(&def.ara.plugin_id) {
                by_plugin.entry(def.ara.plugin_id.clone()).or_default().push(i);
            }
        }

        for (plugin_id, indices) in by_plugin {
            let Some(description) = known_plugins.iter().find(|d| d.id == plugin_id) else {
                // (not failed for good: the plugin list may still be loading, or a scan may add it)
                self.error = format!("{}: not installed", song.channels.vec()[indices[0]].ara.plugin_name);
                continue;
            };
            let mut first: Option<u64> = None;
            let fresh;
            let doc_id;
            if let Some(doc) = self.docs.get(&plugin_id) {
                doc_id = doc.id;
                fresh = false;
            } else {
                fresh = true;
                match self.backend.create_instance(&plugin_id).and_then(|instance| {
                    first = Some(instance);
                    self.backend.make_document(&plugin_id, instance)
                }) {
                    Ok(id) => doc_id = id,
                    Err(why) => {
                        self.error = if self.error.is_empty() { format!("{}: {why}", description.name) } else { self.error.clone() };
                        self.failed.insert(plugin_id.clone());
                        continue;
                    }
                }
                self.docs.insert(plugin_id.clone(), Doc { id: doc_id, channels: BTreeMap::new() });
            }
            self.backend.set_timeline(doc_id, song);

            let mut unbound: Vec<u64> = Vec::new();
            {
                let doc = self.docs.get_mut(&plugin_id).unwrap();
                let mut order = 0usize;
                for &i in &indices {
                    let def = &song.channels.vec()[i];
                    if doc.channels.get(&def.uid).is_some_and(|c| c.path != def.sample_path) {
                        // another sample: the channel starts over (its edits were for the old audio)
                        let old = doc.channels.remove(&def.uid).unwrap();
                        self.backend.remove_channel(doc_id, old.id);
                    }
                    if !doc.channels.contains_key(&def.uid) {
                        let Some(id) = self.backend.make_channel(doc_id, def) else {
                            self.error = format!("channel {}: its sample is not loaded ({})", def.name, def.sample_path);
                            continue;
                        };
                        doc.channels.insert(def.uid, Chan { id, path: def.sample_path.clone(), binding: None, instrument: None, regions: Vec::new(), seen: true });
                    }
                    let c = doc.channels.get_mut(&def.uid).unwrap();
                    c.seen = true;
                    let regions = self.backend.place_regions(doc_id, c.id, song, i);
                    c.regions = regions;
                    if c.binding.is_none() {
                        unbound.push(def.uid);
                    }
                    order += 1;
                }
                let _ = order;
                if fresh {
                    if let Some(pos) = self.pending_archives.iter().position(|a| a.plugin_id == plugin_id) {
                        let archive = self.pending_archives.remove(pos);
                        if !self.backend.restore_archive(doc_id, &archive) {
                            self.error = format!("{}: its saved edits could not be read", description.name);
                        }
                    }
                }
            }

            // an instance for each channel that has none yet (the first one made for the document is used first)
            let doc_id = self.docs[&plugin_id].id;
            for uid in unbound {
                let instance = match first.take() {
                    Some(i) => i,
                    None => match self.backend.create_instance(&plugin_id) {
                        Ok(i) => i,
                        Err(why) => {
                            self.error = format!("{}: {why}", description.name);
                            continue;
                        }
                    },
                };
                let binding = self.docs.get_mut(&plugin_id).unwrap().channels[&uid].id;
                if let Some(instrument) = self.backend.bind(doc_id, binding, instance) {
                    let c = self.docs.get_mut(&plugin_id).unwrap().channels.get_mut(&uid).unwrap();
                    c.binding = Some(instance);
                    c.instrument = Some(instrument);
                }
            }
        }

        // channels that are no longer ARA channels (or gone), then documents without channels
        let gone: Vec<(String, Vec<u64>)> = self
            .docs
            .iter()
            .map(|(id, doc)| (id.clone(), doc.channels.iter().filter(|(_, c)| !c.seen).map(|(uid, _)| *uid).collect()))
            .collect();
        for (plugin_id, uids) in gone {
            let doc_id = self.docs[&plugin_id].id;
            for uid in uids {
                let c = self.docs.get_mut(&plugin_id).unwrap().channels.remove(&uid).unwrap();
                self.backend.remove_channel(doc_id, c.id);
            }
            if self.docs[&plugin_id].channels.is_empty() {
                let doc = self.docs.remove(&plugin_id).unwrap();
                self.backend.remove_document(doc.id);
            }
        }
        self.backend.heartbeat();
    }

    /// The instrument of an ARA channel (after sync), if it was bound.
    pub fn instrument_for(&self, channel: &ChannelDef) -> Option<u64> {
        self.docs.values().find_map(|d| d.channels.get(&channel.uid)).and_then(|c| c.instrument)
    }

    /// The bound instance of an ARA channel.
    pub fn instance_of(&self, channel_uid: u64) -> Option<u64> {
        self.docs.values().find_map(|d| d.channels.get(&channel_uid)).and_then(|c| c.binding)
    }

    /// Tells the plugin's editor which regions to show: the clips `clip_uids` of the channel (empty = all).
    pub fn show_in_editor(&mut self, channel_uid: u64, clip_uids: &[u64]) {
        self.editor_selection.insert(channel_uid, clip_uids.to_vec());
    }

    pub fn editor_selection(&self, channel_uid: u64) -> Option<&[u64]> {
        self.editor_selection.get(&channel_uid).map(Vec::as_slice)
    }

    /// Every document as the plugin archives it now (for saving).
    pub fn archives(&self) -> Vec<AraDocumentArchive> {
        self.docs.values().map(|d| self.backend.archive(d.id)).collect()
    }

    pub fn analysing(&self) -> bool {
        self.backend.analysing()
    }

    pub fn document_count(&self) -> usize {
        self.docs.len()
    }

    pub fn instance_count(&self) -> usize {
        self.docs.values().flat_map(|d| d.channels.values()).filter(|c| c.binding.is_some()).count()
    }

    /// The last problem (a plugin that failed to load or has no ARA), for the UI; empty = none.
    pub fn last_error(&self) -> &str {
        &self.error
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::{AraLink, Song};

    #[derive(Default)]
    struct Fake {
        next: u64,
        instances: Vec<String>,
        documents: Vec<(String, u64)>,
        channels: Vec<(u64, u64)>,
        regions: Vec<usize>,
        binds: Vec<(u64, u64, u64)>,
        removed_channels: Vec<u64>,
        removed_documents: Vec<u64>,
        restored: Vec<String>,
        timelines: Vec<u64>,
        heartbeats: usize,
        archive_ok: bool,
    }

    impl Fake {
        fn id(&mut self) -> u64 {
            self.next += 1;
            self.next
        }
    }

    impl AraBackend for Fake {
        fn available(&self) -> bool {
            true
        }
        fn create_instance(&mut self, plugin_id: &str) -> Result<u64, String> {
            self.instances.push(plugin_id.to_owned());
            Ok(self.id())
        }
        fn make_document(&mut self, plugin_id: &str, instance: u64) -> Result<u64, String> {
            let id = self.id();
            self.documents.push((plugin_id.to_owned(), instance));
            Ok(id)
        }
        fn make_channel(&mut self, document: u64, channel: &ChannelDef) -> Option<u64> {
            if channel.sample_path.is_empty() {
                return None;
            }
            let id = self.id();
            self.channels.push((document, id));
            Some(id)
        }
        fn place_regions(&mut self, _document: u64, _channel: u64, song: &Song, channel_index: usize) -> Vec<u64> {
            self.regions.push(channel_index);
            vec![song.channels.vec()[channel_index].uid]
        }
        fn bind(&mut self, document: u64, channel: u64, instance: u64) -> Option<u64> {
            self.binds.push((document, channel, instance));
            Some(self.id())
        }
        fn remove_channel(&mut self, _document: u64, channel: u64) {
            self.removed_channels.push(channel);
        }
        fn remove_document(&mut self, document: u64) {
            self.removed_documents.push(document);
        }
        fn set_timeline(&mut self, document: u64, _song: &Song) {
            self.timelines.push(document);
        }
        fn restore_archive(&mut self, _document: u64, archive: &AraDocumentArchive) -> bool {
            self.restored.push(archive.plugin_id.clone());
            self.archive_ok
        }
        fn archive(&self, document: u64) -> AraDocumentArchive {
            AraDocumentArchive { plugin_id: format!("plugin-{document}"), archive: "data".into(), archive_id: "id".into() }
        }
        fn analysing(&self) -> bool {
            false
        }
        fn heartbeat(&mut self) {
            self.heartbeats += 1;
        }
    }

    fn song_with(channels: Vec<ChannelDef>) -> Song {
        let mut song = Song::default();
        song.channels.assign(channels);
        song
    }

    fn ara_channel(uid: u64, plugin: &str, sample: &str) -> ChannelDef {
        ChannelDef {
            uid,
            instrument: InstrumentKind::AudioClip,
            sample_path: sample.into(),
            ara: AraLink { plugin_id: plugin.into(), plugin_name: format!("{plugin} name") },
            ..Default::default()
        }
    }

    fn known(plugins: &[(&str, &str, bool)]) -> Vec<PluginDescription> {
        plugins.iter().map(|(id, name, ara)| PluginDescription { id: (*id).into(), name: (*name).into(), has_ara: *ara }).collect()
    }

    #[test]
    fn only_ara_plugins_of_the_list_are_hosted_by_name() {
        let list = known(&[("b", "Zeta", true), ("a", "Alpha", true), ("c", "Beta", false)]);
        let ara = AraHost::<Fake>::ara_plugins(&list);
        assert_eq!(ara.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Alpha", "Zeta"]);
        assert!(is_ara(&list[0]) && !is_ara(&list[2]));
    }

    #[test]
    fn sync_makes_one_document_per_plugin_and_one_instance_per_channel() {
        let mut host = AraHost::new(Fake::default());
        let song = song_with(vec![ara_channel(1, "p1", "a.wav"), ara_channel(2, "p1", "b.wav"), ara_channel(3, "p2", "c.wav")]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true), ("p2", "Two", true)]));
        assert_eq!(host.document_count(), 2);
        assert_eq!(host.instance_count(), 3);
        assert!(host.archives().len() == 2);
        assert_eq!(host.backend().documents.len(), 2);
        assert_eq!(host.backend().instances.len(), 3); // one first + two binds... one per channel
        assert_eq!(host.backend().regions.len(), 3);
        assert_eq!(host.backend().heartbeats, 1);
        assert!(host.instrument_for(&song.channels.vec()[0]).is_some());
    }

    #[test]
    fn a_second_sync_keeps_the_documents_and_drops_gone_channels() {
        let mut host = AraHost::new(Fake::default());
        let mut song = song_with(vec![ara_channel(1, "p1", "a.wav"), ara_channel(2, "p1", "b.wav")]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        let documents = host.document_count();
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.document_count(), documents);
        assert_eq!(host.backend().documents.len(), 1);
        assert_eq!(host.backend().regions.len(), 4);
        // the second channel goes: its model objects are removed
        song.channels.assign(vec![ara_channel(1, "p1", "a.wav")]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.backend().removed_channels.len(), 1);
        assert_eq!(host.instance_count(), 1);
        // no channel left: the document goes too
        song.channels.assign(vec![]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.document_count(), 0);
        assert_eq!(host.backend().removed_documents.len(), 1);
    }

    #[test]
    fn another_sample_starts_the_channel_over() {
        let mut host = AraHost::new(Fake::default());
        let mut song = song_with(vec![ara_channel(1, "p1", "a.wav")]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        song.channels.edit()[0].sample_path = "other.wav".into();
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.backend().removed_channels.len(), 1);
        assert_eq!(host.instance_count(), 1);
    }

    #[test]
    fn a_saved_archive_goes_to_its_fresh_document_once() {
        let mut host = AraHost::new(Fake::default());
        let mut song = song_with(vec![ara_channel(1, "p1", "a.wav")]);
        song.ara_documents.push(AraDocumentArchive { plugin_id: "p1".into(), archive: "AAA".into(), archive_id: "id".into() });
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.backend().restored, vec!["p1"]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.backend().restored.len(), 1);
    }

    #[test]
    fn a_missing_plugin_is_reported_and_not_retried_for_good() {
        let mut host = AraHost::new(Fake::default());
        let song = song_with(vec![ara_channel(1, "p1", "a.wav")]);
        host.sync(&song, 48_000.0, &[]);
        assert!(host.last_error().contains("not installed"));
        assert_eq!(host.document_count(), 0);
    }

    #[test]
    fn a_channel_without_a_sample_is_not_hosted() {
        let mut host = AraHost::new(Fake::default());
        let song = song_with(vec![ara_channel(1, "p1", "")]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        assert_eq!(host.document_count(), 0); // the empty document goes at the end of sync
        assert_eq!(host.instance_count(), 0);
        assert!(host.last_error().contains("sample is not loaded"));
    }

    #[test]
    fn editor_selection_and_reset() {
        let mut host = AraHost::new(Fake::default());
        let song = song_with(vec![ara_channel(1, "p1", "a.wav")]);
        host.sync(&song, 48_000.0, &known(&[("p1", "One", true)]));
        host.show_in_editor(1, &[7, 9]);
        assert_eq!(host.editor_selection(1), Some(&[7u64, 9][..]));
        host.reset();
        assert_eq!(host.document_count(), 0);
        assert_eq!(host.backend().removed_documents.len(), 1);
    }
}
