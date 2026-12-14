//! Port of `src/core/MissingFiles.h` / `.cpp`: the missing-file list, path keys, relocation scoring and search, the
//! folder list, the load-failure check and the walk over a song's channels, effects, Patcher graphs and video tracks.

use lynx_core::cowvector::CowVector;
use lynx_core::song::mixer::{EffectSlot, PatcherDoc};
use lynx_core::song::{ChannelDef, InstrumentKind, Song};
use lynx_engine_i::video_player;
use std::collections::{BTreeMap, BTreeSet};

/// One file a project references that doesn't exist on this PC.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissingFile {
    /// As the project saved it.
    pub path: String,
    /// "Kick", "Audio clip: Vocals", "Insert 3: Newtone".
    pub used_by: Vec<String>,
    /// The copy picked on this PC ("" = still missing).
    pub found: String,
    /// The user chose to leave it missing.
    pub skipped: bool,
}

/// A plugin a project uses that isn't installed here, and what LYNX put in its place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissingPlugin {
    pub name: String,
    pub used_by: Vec<String>,
    /// "Built-in synth", "Removed from the mixer"...
    pub replacement: String,
    /// What "{0}" in `replacement` stands for.
    pub replacement_arg: String,
}

/// Whether the plugin host's load-failure line ("<name>: <why>") is about a plugin `list` already names. A plugin
/// that is not installed fails to load too: the window listed it twice, the second time as "installed but did not
/// load".
pub fn lists_failure(list: &[MissingPlugin], line: &str) -> bool {
    list.iter().any(|p| {
        p.name == line || line.strip_prefix(&p.name).is_some_and(|rest| rest.starts_with(": "))
    })
}

/// The entry a list-box row shows, or `None` for a row past the end of `list`. JUCE's ListBox also asks for rows
/// below the last one; the Missing files window read past its list there and crashed on opening (issue #165).
pub fn list_row_entry<T>(list: &[T], row: i32) -> Option<&T> {
    if row < 0 {
        return None;
    }
    list.get(row as usize)
}

fn is_separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// Lower-case, one kind of separator, no trailing separator: two spellings of the same path compare equal.
fn path_key(path: &str) -> String {
    let mut key: String = path.chars().map(|c| if is_separator(c) { '/' } else { c.to_ascii_lowercase() }).collect();
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    key
}

fn path_parts(path: &str) -> Vec<String> {
    path_key(path).split('/').filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

/// The last component of a path saved on Windows or elsewhere ('\\' and '/' both separate).
pub fn path_file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(at) => &trimmed[at + 1..],
        None => trimmed,
    }
}

/// Adds `user` to the entry for `path` (one entry per path, case-insensitive on the separators and letters).
pub fn add_missing_file(list: &mut Vec<MissingFile>, path: &str, user: &str) {
    if path.is_empty() {
        return;
    }
    let key = path_key(path);
    let at = list.iter().position(|m| path_key(&m.path) == key);
    let i = match at {
        Some(i) => i,
        None => {
            list.push(MissingFile { path: path.to_owned(), ..Default::default() });
            list.len() - 1
        }
    };
    if !user.is_empty() && !list[i].used_by.iter().any(|u| u == user) {
        list[i].used_by.push(user.to_owned());
    }
}

/// How well a found file matches a missing path: 0 = different file name; otherwise 1 + the number of trailing folder
/// names they share. Case-insensitive.
pub fn relocation_score(missing_path: &str, candidate: &str) -> i32 {
    let a = path_parts(missing_path);
    let b = path_parts(candidate);
    if a.is_empty() || b.is_empty() || a.last() != b.last() {
        return 0;
    }
    let mut score = 1;
    let mut i = 2;
    while i <= a.len().min(b.len()) && a[a.len() - i] == b[b.len() - i] {
        score += 1;
        i += 1;
    }
    score
}

/// For each missing file not yet found or skipped, picks the best candidate by [`relocation_score`] (ties: the first).
/// Returns how many were newly found.
pub fn relocate_by_name(missing: &mut [MissingFile], candidates: &[String]) -> i32 {
    let mut by_name: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for c in candidates {
        by_name.entry(path_key(path_file_name(c))).or_default().push(c);
    }
    let mut found = 0;
    for m in missing.iter_mut() {
        if !m.found.is_empty() || m.skipped {
            continue;
        }
        let Some(list) = by_name.get(&path_key(path_file_name(&m.path))) else { continue };
        let mut best = 0;
        for c in list {
            let s = relocation_score(&m.path, c);
            if s > best {
                best = s;
                m.found = (*c).clone();
            }
        }
        if best > 0 {
            found += 1;
        }
    }
    found
}

// --- the walk over a song's samples ---------------------------------------------------------------------------------

fn channel_user(c: &ChannelDef) -> String {
    if c.instrument == InstrumentKind::AudioClip { format!("Audio clip: {}", c.name) } else { c.name.clone() }
}

/// The instruments whose own `sample_path` is a user sample.
fn uses_channel_sample(kind: InstrumentKind) -> bool {
    matches!(
        kind,
        InstrumentKind::Sampler
            | InstrumentKind::AudioClip
            | InstrumentKind::Granulizer
            | InstrumentKind::Wavetraveller
            | InstrumentKind::Fruityslicer
            | InstrumentKind::Slicex
            | InstrumentKind::Threeosc
            | InstrumentKind::Soundfont
    )
}

/// "Rack (Patcher)" once, however deep the Patcher.
fn in_patcher(user: &str) -> String {
    if user.ends_with(" (Patcher)") { user.to_owned() } else { format!("{user} (Patcher)") }
}

fn slot_samples(slot: &mut EffectSlot, user: &str, f: &mut impl FnMut(&mut String, &str)) {
    f(&mut slot.sample_path, &format!("{user}: effect"));
    for branch in &mut slot.branches {
        for child in &mut branch.chain {
            slot_samples(child, user, f);
        }
    }
    doc_samples(&mut slot.patcher, &in_patcher(user), f);
}

fn channel_samples(c: &mut ChannelDef, user: &str, f: &mut impl FnMut(&mut String, &str)) {
    let own = if user.is_empty() { channel_user(c) } else { user.to_owned() };
    if uses_channel_sample(c.instrument) {
        f(&mut c.sample_path, &own);
    }
    if c.instrument != InstrumentKind::Flkeys {
        for z in &mut c.zones {
            f(&mut z.path, if user.is_empty() { &c.name } else { user });
        }
    }
    // Online Sessions' renders
    for s in &mut c.stand_ins {
        f(&mut s.path, &format!("{}: stand-in", if user.is_empty() { &c.name } else { user }));
    }
    // a frozen channel's audio
    for s in &mut c.freeze.stems {
        f(&mut s.path, &format!("{}: frozen audio", if user.is_empty() { &c.name } else { user }));
    }
    // the Video Player's video (its path is inside FL's state)
    if c.instrument == InstrumentKind::Videoplayer {
        if let Some(mut vs) = video_player::read(c.plugin_state.vec()) {
            if !vs.path.is_empty() {
                let mut path = vs.path.clone();
                f(&mut path, &format!("{}: video", if user.is_empty() { &c.name } else { user }));
                if path != vs.path {
                    vs.path = path;
                    c.plugin_state = CowVector::from(video_player::write(&vs));
                }
            }
        }
    }
    doc_samples(&mut c.patcher, &in_patcher(if user.is_empty() { &c.name } else { user }), f);
}

fn doc_samples(doc: &mut PatcherDoc, user: &str, f: &mut impl FnMut(&mut String, &str)) {
    for n in doc.nodes.edit() {
        if n.generator {
            channel_samples(&mut n.channel, user, f);
        } else {
            slot_samples(&mut n.effect, user, f);
        }
        for h in &mut n.bus_heads {
            if let Some(head) = &mut h.head {
                slot_samples(head, user, f);
            }
        }
    }
}

/// Every user sample of the song (channels, video tracks, mixer stand-ins and effects, Patcher graphs), each with the
/// name the window shows for it.
fn for_each_sample(song: &mut Song, f: &mut impl FnMut(&mut String, &str)) {
    for c in song.channels.edit() {
        channel_samples(c, "", f);
    }
    for (t, track) in song.video_tracks.iter_mut().enumerate() {
        let name = if track.name.is_empty() { format!("Video {}", t + 1) } else { track.name.clone() };
        for clip in &mut track.clips {
            f(&mut clip.path, &name);
        }
    }
    for (t, track) in song.mixer.edit().iter_mut().enumerate() {
        let insert = if track.name.is_empty() {
            if t == 0 { "Master".to_owned() } else { format!("Insert {t}") }
        } else {
            track.name.clone()
        };
        for s in &mut track.stand_ins {
            f(&mut s.path, &format!("{insert}: stand-in"));
        }
        for slot in track.effects.edit() {
            slot_samples(slot, &insert, f);
        }
    }
}

/// The user samples a `.lynx` song references that `file_exists` says are gone, one entry per path with its users.
pub fn find_missing_samples(song: &Song, file_exists: impl Fn(&str) -> bool) -> Vec<MissingFile> {
    let mut list = Vec::new();
    let mut known: BTreeMap<String, bool> = BTreeMap::new(); // each file is checked once
    // the walk relinks as it goes (the Video Player's path): a copy keeps the caller's song as it is
    let mut copy = song.clone();
    for_each_sample(&mut copy, &mut |path, user| {
        if path.is_empty() {
            return;
        }
        let key = path_key(path);
        let gone = match known.get(&key) {
            Some(&gone) => gone,
            None => {
                let gone = !file_exists(path);
                known.insert(key, gone);
                gone
            }
        };
        if gone {
            add_missing_file(&mut list, path, user);
        }
    });
    list
}

/// Points the song's samples at their found copies: original path -> found path (case and separators ignored).
/// Returns how many references changed.
pub fn apply_relocations(song: &mut Song, relocations: &BTreeMap<String, String>) -> i32 {
    if relocations.is_empty() {
        return 0;
    }
    let by_key: BTreeMap<String, String> = relocations.iter().map(|(from, to)| (path_key(from), to.clone())).collect();
    let mut changed = 0;
    for_each_sample(song, &mut |path, _| {
        if path.is_empty() {
            return;
        }
        if let Some(to) = by_key.get(&path_key(path)) {
            if *to != *path {
                *path = to.clone();
                changed += 1;
            }
        }
    });
    changed
}

/// Lists the files under `folder` whose names match a missing file. `list_folder(folder, on_entry)` reports each entry/// as (path, is_folder); `on_entry` returning false stops the walk. `max_entries` bounds it (0 = no bound);
/// `cancelled` is polled between entries; `on_hit` is told each match as soon as it is found.
pub fn search_folder_for_missing(
    missing: &[MissingFile],
    folder: &str,
    mut list_folder: impl FnMut(&str, &mut dyn FnMut(&str, bool) -> bool),
    max_entries: usize,
    cancelled: impl Fn() -> bool,
    mut on_hit: impl FnMut(&str),
) -> Vec<String> {    let wanted: BTreeSet<String> = missing
        .iter()
        .filter(|m| m.found.is_empty() && !m.skipped)
        .map(|m| path_key(path_file_name(&m.path)))
        .collect();
    let mut hits = Vec::new();
    if wanted.is_empty() || folder.is_empty() {
        return hits;
    }
    let mut pending = vec![folder.to_owned()];
    let mut visited = BTreeSet::new();
    let mut entries = 0usize;
    let mut stop = false;
    while let Some(current) = pending.pop() {
        if stop {
            break;
        }
        if !visited.insert(path_key(&current)) {
            continue;
        }
        list_folder(&current, &mut |path, is_folder| {
            if max_entries > 0 {
                entries += 1;
                if entries > max_entries {
                    stop = true;
                    return false;
                }
            }
            if cancelled() {
                stop = true;
                return false;
            }
            if is_folder {
                pending.push(path.to_owned());
            } else if wanted.contains(&path_key(path_file_name(path))) {
                hits.push(path.to_owned());
                on_hit(path);
            }
            true
        });
    }
    hits
}

/// The search's matches replace what it placed before: the entries `placed_by_search` marked lose their place, then
/// the best of `candidates` is picked again.
pub fn relocate_from_search(missing: &mut [MissingFile], placed_by_search: &[bool], candidates: &[String]) -> i32 {
    for i in 0..missing.len().min(placed_by_search.len()) {
        if placed_by_search[i] && !missing[i].skipped {
            missing[i].found.clear();
        }
    }
    relocate_by_name(missing, candidates)
}

/// The places chosen: original path -> found path (found and not skipped).
pub fn relocation_map(missing: &[MissingFile]) -> BTreeMap<String, String> {
    missing
        .iter()
        .filter(|m| !m.found.is_empty() && !m.skipped)
        .map(|m| (m.path.clone(), m.found.clone()))
        .collect()
}

/// Where `path` goes under `relocations` (exact, then by path key); "" when it stays.
pub fn relocated_path(relocations: &BTreeMap<String, String>, path: &str) -> String {
    if path.is_empty() || relocations.is_empty() {
        return String::new();
    }
    if let Some(to) = relocations.get(path) {
        return to.clone();
    }
    let key = path_key(path);
    for (from, to) in relocations {
        if path_key(from) == key {
            return to.clone();
        }
    }
    String::new()
}

/// The remembered search folders: one per line, trimmed, no repeats (by path key).
pub fn parse_folder_list(text: &str) -> Vec<String> {
    let mut folders = Vec::new();
    let mut seen = BTreeSet::new();
    for raw in text.split('\n') {
        let line = raw.trim_end_matches(['\r', ' ', '\t']).trim_start_matches([' ', '\t']);
        if !line.is_empty() && seen.insert(path_key(line)) {
            folders.push(line.to_owned());
        }
    }
    folders
}

pub fn folder_list_text(folders: &[String]) -> String {
    folders.iter().map(|f| format!("{f}\n")).collect()
}

/// Puts `folder` first (dropping an earlier spelling of it) and keeps at most `limit` (0 = no limit).
pub fn remember_folder(folders: &mut Vec<String>, folder: &str, limit: usize) {
    if folder.is_empty() {
        return;
    }
    let key = path_key(folder);
    folders.retain(|f| path_key(f) != key);
    folders.insert(0, folder.to_owned());
    if limit > 0 && folders.len() > limit {
        folders.truncate(limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issue159Tests.inc (issue159_missing_file_search_streams_its_matches)
    #[test]
    fn issue159_missing_file_search_streams_its_matches() {
        let mut missing = Vec::new();
        add_missing_file(&mut missing, "C:\\Sounds\\Genesis\\GenesiSF.sf2", "Soundfont player");
        add_missing_file(&mut missing, "C:\\Drums\\kick.wav", "Kick");
        let tree: BTreeMap<&str, Vec<(&str, bool)>> = BTreeMap::from([
            ("/d", vec![("Genesis", true), ("other", true)]), // (walked last folder first: "other", then "Genesis")
            ("/d/other", vec![("GenesiSF.sf2", false), ("snare.wav", false)]),
            ("/d/Genesis", vec![("GenesiSF.sf2", false)]),
        ]);
        let lister = |folder: &str, on_entry: &mut dyn FnMut(&str, bool) -> bool| {
            if let Some(entries) = tree.get(folder) {
                for (name, is_folder) in entries {
                    if !on_entry(&format!("{folder}/{name}"), *is_folder) {
                        return;
                    }
                }
            }
        };
        let mut streamed: Vec<String> = Vec::new();
        let hits = search_folder_for_missing(&missing, "/d", lister, 0, || false, |h| streamed.push(h.to_owned()));
        assert_eq!(streamed, hits);
        assert_eq!(hits.len(), 2); // each match told as it was found, the same as the result

        // picked again from the matches so far: the first one now, the better one (same parent folder) once it comes
        let mut placed = vec![true; missing.len()];
        let mut files = missing.clone();
        assert_eq!(relocate_from_search(&mut files, &placed, &hits[..1]), 1);
        assert_eq!(files[0].found, "/d/other/GenesiSF.sf2");
        assert_eq!(relocate_from_search(&mut files, &placed, &hits), 1);
        assert_eq!(files[0].found, "/d/Genesis/GenesiSF.sf2");
        assert!(files[1].found.is_empty());

        // a file the search didn't begin with (located or skipped by hand) is left alone
        files = missing.clone();
        files[0].found = "/x/GenesiSF.sf2".into();
        placed[0] = false;
        relocate_from_search(&mut files, &placed, &hits);
        assert_eq!(files[0].found, "/x/GenesiSF.sf2");

        // cancelled: the walk ends at the next entry
        let mut calls = 0;
        let counting = |folder: &str, on_entry: &mut dyn FnMut(&str, bool) -> bool| {
            calls += 1;
            lister(folder, on_entry);
        };
        let none = search_folder_for_missing(&missing, "/d", counting, 0, || true, |_| {});
        assert!(none.is_empty());
        assert_eq!(calls, 1);
    }

    // tests/Q1c190rzTests.inc (q1c190rz_missing_files_lists_a_plugin_once)
    #[test]
    fn q1c190rz_missing_files_lists_a_plugin_once() {
        let list = vec![MissingPlugin {
            name: "LYNX Test Missing".into(),
            used_by: vec!["Clap".into()],
            replacement: "Bypassed".into(),
            replacement_arg: String::new(),
        }];
        assert!(lists_failure(&list, "LYNX Test Missing: plugin not installed or not scanned"));
        assert!(lists_failure(&list, "LYNX Test Missing"));
        assert!(!lists_failure(&list, "LYNX Test Missing 2: the plugin could not start"));
        assert!(!lists_failure(&list, "Other: plugin not installed or not scanned"));
        assert!(!lists_failure(&list, "LYNX Test Missing:")); // (no reason after the name: not the host's form)
    }

    // tests/Q1a190rwTests.inc (the missing-file half: the walk finds the video player's video and relinks it)
    #[test]
    fn q1a190rw_missing_samples_walk_relinks() {
        use lynx_core::song::{VideoClip, VideoTrack};
        let mut song = Song::default();
        let mut piano = ChannelDef::default();
        piano.name = "Piano".into();
        piano.instrument = InstrumentKind::Soundfont;
        piano.sample_path = "/gone/SGM-V2.01.sf2".into();
        song.channels.push(piano);
        let mut player = ChannelDef::default();
        player.name = "Video".into();
        player.instrument = InstrumentKind::Videoplayer;
        let mut vs = video_player::Settings::default();
        vs.path = "/gone/cut.mp4".into();
        vs.volume = 90;
        player.plugin_state = CowVector::from(video_player::write(&vs));
        song.channels.push(player);
        let mut track = VideoTrack::default();
        track.clips.push(VideoClip { path: "/gone/scene.mov".into(), length: 4.0, ..Default::default() });
        song.video_tracks.push(track);

        let missing = find_missing_samples(&song, |_| false);
        assert_eq!(missing.len(), 3);
        let listed = |path: &str, user: &str| missing.iter().any(|m| m.path == path && m.used_by.iter().any(|u| u == user));
        assert!(listed("/gone/SGM-V2.01.sf2", "Piano"));
        assert!(listed("/gone/cut.mp4", "Video: video"));
        assert!(listed("/gone/scene.mov", "Video 1"));

        let moved: BTreeMap<String, String> = BTreeMap::from([
            ("/gone/SGM-V2.01.sf2".to_owned(), "/here/SGM-V2.01.sf2".to_owned()),
            ("/gone/cut.mp4".to_owned(), "/here/cut.mp4".to_owned()),
            ("/gone/scene.mov".to_owned(), "/here/scene.mov".to_owned()),
        ]);
        assert_eq!(apply_relocations(&mut song, &moved), 3);
        assert_eq!(song.channels[0].sample_path, "/here/SGM-V2.01.sf2");
        let after = video_player::read_or_default(song.channels[1].plugin_state.vec());
        assert_eq!(after.path, "/here/cut.mp4");
        assert_eq!(after.volume, 90); // the rest of the player's state kept
        assert_eq!(song.video_tracks[0].clips[0].path, "/here/scene.mov");
        // nothing left to relocate: the state is not written again
        let state = song.channels[1].plugin_state.clone();
        assert_eq!(apply_relocations(&mut song, &moved), 0);
        assert_eq!(song.channels[1].plugin_state, state);
    }

    // tests/tests.cpp (missing_files_names_and_scores)
    #[test]
    fn missing_files_names_and_scores() {
        assert_eq!(path_file_name("C:\\Samples\\Drums\\Kick 01.wav"), "Kick 01.wav");
        assert_eq!(path_file_name("/home/u/loops/beat.flac"), "beat.flac");
        assert_eq!(path_file_name("D:/mixed\\sep/x.wav/"), "x.wav");
        assert_eq!(path_file_name("plain.wav"), "plain.wav");
        assert_eq!(relocation_score("C:\\Old\\Drums\\Kicks\\kick.wav", "/new/Drums/Kicks/KICK.WAV"), 3);
        assert_eq!(relocation_score("C:\\Old\\Drums\\Kicks\\kick.wav", "/new/other/kick.wav"), 1);
        assert_eq!(relocation_score("C:\\Old\\kick.wav", "/new/kick2.wav"), 0);
    }

    // tests/tests.cpp (missing_files_find_in_song)
    #[test]
    fn missing_files_find_in_song() {
        use lynx_core::song::channel::SampleZone;
        use lynx_core::song::mixer::{EffectBranch, MixerTrack};
        let channel = |name: &str, kind: InstrumentKind, path: &str| {
            let mut c = ChannelDef::default();
            c.name = name.to_owned();
            c.instrument = kind;
            c.sample_path = path.to_owned();
            c
        };
        let mut song = Song::default();
        let mut a = channel("Kick", InstrumentKind::Sampler, "C:\\gone\\kick.wav");
        a.zones.push(SampleZone { path: "C:\\gone\\piano_c4.wav".into(), ..Default::default() });
        for c in [
            a,
            channel("Vox", InstrumentKind::AudioClip, "C:\\gone\\vox.wav"),
            channel("Here", InstrumentKind::Sampler, "C:\\here\\snare.wav"),
            channel("GMS", InstrumentKind::Gms, "C:\\FL\\gms waves"), // installation data: not listed
            channel("Kick 2", InstrumentKind::Sampler, "c:/GONE/KICK.wav"), // same file, other spelling
        ] {
            song.channels.push(c);
        }
        song.mixer = CowVector::from_vec(vec![MixerTrack::default(); 3]);
        let mut fx = EffectSlot::default();
        fx.sample_path = "C:\\gone\\tune.wav".into();
        let mut parallel = EffectSlot::default();
        parallel.branches.push(EffectBranch { chain: vec![fx], gain: 1.0 });
        song.mixer.edit()[2].effects.push(parallel);
        song.mixer.edit()[2].name = "Lead".into();

        let exists = |p: &str| p.contains("here") || p.contains("FL");
        let mut missing = find_missing_samples(&song, exists);
        assert_eq!(missing.len(), 4);
        assert_eq!(missing[0].path, "C:\\gone\\kick.wav");
        assert_eq!(missing[0].used_by, vec!["Kick", "Kick 2"]);
        assert_eq!(missing[1].path, "C:\\gone\\piano_c4.wav");
        assert_eq!(missing[1].used_by[0], "Kick");
        assert_eq!(missing[2].used_by[0], "Audio clip: Vox");
        assert_eq!(missing[3].used_by[0], "Lead: effect");

        // candidates from a search: the deeper path match wins; one stays missing
        let hits: Vec<String> = ["/lib/other/kick.wav", "/lib/gone/kick.wav", "/lib/x/vox.wav", "/lib/y/tune.wav"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(relocate_by_name(&mut missing, &hits), 3);
        assert_eq!(missing[0].found, "/lib/gone/kick.wav");
        assert!(missing[1].found.is_empty());
        missing[3].skipped = true; // skipped: not applied
        let map = relocation_map(&missing);
        assert_eq!(map.len(), 2);
        assert_eq!(apply_relocations(&mut song, &map), 3); // both spellings of kick.wav + vox
        assert_eq!(song.channels.get(0).unwrap().sample_path, "/lib/gone/kick.wav");
        assert_eq!(song.channels.get(4).unwrap().sample_path, "/lib/gone/kick.wav");
        assert_eq!(song.channels.get(1).unwrap().sample_path, "/lib/x/vox.wav");
        assert_eq!(song.channels.get(2).unwrap().sample_path, "C:\\here\\snare.wav");
        assert_eq!(song.mixer.get(2).unwrap().effects[0].branches[0].chain[0].sample_path, "C:\\gone\\tune.wav");
        let mut copy = song.clone();
        let tune = BTreeMap::from([("C:\\gone\\tune.wav".to_owned(), "/t.wav".to_owned())]);
        assert_eq!(apply_relocations(&mut copy, &tune), 1);
        assert_eq!(copy.mixer.get(2).unwrap().effects[0].branches[0].chain[0].sample_path, "/t.wav");
    }

    // tests/tests.cpp (missing_files_inside_patcher)
    #[test]
    fn missing_files_inside_patcher() {
        use lynx_core::song::mixer::{BusHead, MixerTrack, PatchNode};
        let mut song = Song::default();
        let mut inner = ChannelDef::default();
        inner.name = "Pad".into();
        inner.instrument = InstrumentKind::Sampler;
        inner.sample_path = "C:\\gone\\pad.wav".into();
        let mut nested = ChannelDef::default();
        nested.instrument = InstrumentKind::Patcher;
        nested.patcher.nodes = CowVector::from_vec(vec![PatchNode { generator: true, channel: inner.clone(), ..Default::default() }]);
        let mut patch = ChannelDef::default();
        patch.name = "Rack".into();
        patch.instrument = InstrumentKind::Patcher;
        patch.patcher.nodes = CowVector::from_vec(vec![
            PatchNode { generator: true, channel: nested, ..Default::default() },
            PatchNode { effect: EffectSlot { sample_path: "C:\\gone\\tune.wav".into(), ..Default::default() }, ..Default::default() },
        ]);
        patch.patcher.nodes.edit()[1].bus_heads.push(BusHead {
            head: Some(EffectSlot { sample_path: "C:\\gone\\tune.wav".into(), ..Default::default() }), // same file: one entry
            ..Default::default()
        });
        song.channels.push(patch);
        song.mixer = CowVector::from_vec(vec![MixerTrack::default(); 2]);
        let mut fx_patcher = EffectSlot::default();
        fx_patcher.patcher.nodes = CowVector::from_vec(vec![PatchNode {
            generator: true,
            channel: ChannelDef { sample_path: "C:\\gone\\hit.wav".into(), ..inner },
            ..Default::default()
        }]);
        song.mixer.edit()[1].effects.push(fx_patcher);

        let missing = find_missing_samples(&song, |_| false);
        assert_eq!(missing.len(), 3);
        assert_eq!(missing[0].path, "C:\\gone\\pad.wav");
        assert_eq!(missing[0].used_by[0], "Rack (Patcher)");
        assert_eq!(missing[1].path, "C:\\gone\\tune.wav");
        assert_eq!(missing[1].used_by[0], "Rack (Patcher): effect");
        assert_eq!(missing[2].path, "C:\\gone\\hit.wav");
        assert_eq!(missing[2].used_by[0], "Insert 1 (Patcher)");
        let moved = BTreeMap::from([
            ("C:\\gone\\pad.wav".to_owned(), "/p.wav".to_owned()),
            ("C:\\gone\\tune.wav".to_owned(), "/t.wav".to_owned()),
            ("C:\\gone\\hit.wav".to_owned(), "/h.wav".to_owned()),
        ]);
        assert_eq!(apply_relocations(&mut song, &moved), 4);
        assert_eq!(song.channels.get(0).unwrap().patcher.nodes.vec()[1].bus_heads[0].head.as_ref().unwrap().sample_path, "/t.wav");
        assert_eq!(song.channels.get(0).unwrap().patcher.nodes.vec()[0].channel.patcher.nodes.vec()[0].channel.sample_path, "/p.wav");
        assert_eq!(song.channels.get(0).unwrap().patcher.nodes.vec()[1].effect.sample_path, "/t.wav");
        assert_eq!(song.mixer.get(1).unwrap().effects[0].patcher.nodes.vec()[0].channel.sample_path, "/h.wav");
    }

    // tests/tests.cpp (missing_files_folder_search): the entry bound, cancel, and nothing left to find
    #[test]
    fn missing_files_folder_search_bounds_and_nothing_to_find() {
        let tree: BTreeMap<&str, Vec<(&str, bool)>> = BTreeMap::from([
            ("/r", vec![("a", true), ("b", true)]),
            ("/r/a", vec![("deep", true)]),
            ("/r/a/deep", vec![("Kicks", true)]),
            ("/r/a/deep/Kicks", vec![("Kick.WAV", false)]),
            ("/r/b", vec![("kick.wav", false), ("hat.wav", false), ("unrelated.wav", false)]),
        ]);
        let listed = std::cell::Cell::new(0usize);
        let mut lister = |folder: &str, on_entry: &mut dyn FnMut(&str, bool) -> bool| {
            if let Some(entries) = tree.get(folder) {
                for (name, is_folder) in entries {
                    listed.set(listed.get() + 1);
                    if !on_entry(&format!("{folder}/{name}"), *is_folder) {
                        return;
                    }
                }
            }
        };
        let mut missing = Vec::new();
        add_missing_file(&mut missing, "C:\\Old\\Kicks\\kick.wav", "Kick");
        add_missing_file(&mut missing, "C:\\Old\\hat.wav", "Hat");
        add_missing_file(&mut missing, "C:\\Old\\ride.wav", "Ride");

        let hits = search_folder_for_missing(&missing, "/r", &mut lister, 0, || false, |_| {});
        assert_eq!(hits.len(), 3);
        assert_eq!(relocate_by_name(&mut missing, &hits), 2);
        assert!(missing[0].found.contains("Kicks")); // the copy in a "Kicks" folder matches better
        assert!(missing[1].found.contains("hat.wav"));
        assert!(missing[2].found.is_empty());

        // a bounded walk stops early
        let unfound = vec![MissingFile { path: "C:\\Old\\Kicks\\kick.wav".into(), ..Default::default() }];
        assert!(search_folder_for_missing(&unfound, "/r", &mut lister, 2, || false, |_| {}).len() <= 1);
        // a cancelled one finds nothing
        assert!(search_folder_for_missing(&unfound, "/r", &mut lister, 0, || true, |_| {}).is_empty());
        // nothing left to find: no walk at all
        missing[2].skipped = true;
        listed.set(0);
        assert!(search_folder_for_missing(&missing, "/r", &mut lister, 0, || false, |_| {}).is_empty());
        assert_eq!(listed.get(), 0);
    }

    #[test]
    fn path_keys_and_names() {
        assert_eq!(path_file_name("C:\\a\\b.wav"), "b.wav");
        assert_eq!(path_file_name("/a/b/"), "b");
        assert_eq!(path_file_name("b.wav"), "b.wav");
        assert_eq!(path_file_name("/"), "");
        // separator and case spellings are one entry
        let mut list = Vec::new();
        add_missing_file(&mut list, "C:\\Sounds\\Kick.wav", "Kick");
        add_missing_file(&mut list, "c:/sounds/kick.WAV", "Kick");
        add_missing_file(&mut list, "c:/sounds/kick.WAV", "Snare");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].used_by, vec!["Kick", "Snare"]);
        add_missing_file(&mut list, "", "x");
        assert_eq!(list.len(), 1);
        // relocation score: trailing folders in common
        assert_eq!(relocation_score("Drums\\Kicks\\kick.wav", "/x/Kicks/kick.wav"), 2);
        assert_eq!(relocation_score("Drums\\Kicks\\kick.wav", "/x/other/kick.wav"), 1);
        assert_eq!(relocation_score("Drums\\Kicks\\kick.wav", "/x/Kicks/snare.wav"), 0);
        // the map and a lookup by key
        let mut m = MissingFile { path: "C:\\A\\x.wav".into(), found: "/b/x.wav".into(), ..Default::default() };
        let map = relocation_map(&[m.clone()]);
        assert_eq!(relocated_path(&map, "C:\\A\\x.wav"), "/b/x.wav");
        assert_eq!(relocated_path(&map, "c:/a/x.wav"), "/b/x.wav");
        assert_eq!(relocated_path(&map, "/other.wav"), "");
        m.skipped = true;
        assert!(relocation_map(&[m]).is_empty());
    }

    #[test]
    fn folder_list_round_trip() {
        let text = "  /a  \r\n/b\n/a\n\n/c\t\n";
        let folders = parse_folder_list(text);
        assert_eq!(folders, vec!["/a", "/b", "/c"]);
        assert_eq!(folder_list_text(&folders), "/a\n/b\n/c\n");
        let mut remembered = vec!["/a".to_owned(), "/b".to_owned()];
        remember_folder(&mut remembered, "/b", 2);
        assert_eq!(remembered, vec!["/b", "/a"]);
        remember_folder(&mut remembered, "/c", 2);
        assert_eq!(remembered, vec!["/c", "/b"]);
        // case and separators: the same folder
        remember_folder(&mut remembered, "/B", 0);
        assert_eq!(remembered, vec!["/B", "/c"]);
    }

    // a non-ASCII path never panics and keys by its characters
    #[test]
    fn non_ascii_paths() {
        assert_eq!(path_file_name("/tmp/日本語/キック.wav"), "キック.wav");
        assert_eq!(path_file_name("C:\\Música\\ção.wav"), "ção.wav");
        let mut list = Vec::new();
        add_missing_file(&mut list, "/tmp/日本語/キック.wav", "Kick");
        add_missing_file(&mut list, "/TMP/日本語/キック.WAV", "Kick");
        assert_eq!(list.len(), 1);
        assert_eq!(relocation_score("/a/日本語/キック.wav", "/b/日本語/キック.wav"), 2);
        let folders = parse_folder_list("/música\n/Música\n");
        assert_eq!(folders, vec!["/música"]);
    }
}
