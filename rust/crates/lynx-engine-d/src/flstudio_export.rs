//! Export to FL Studio: the file side. Port of `src/engine/FlStudioExport.{h,cpp}` — the
//! package writing (a `.flp` next to the samples it names, or FL's "Zipped loop package": one
//! `.zip` with the `.flp` and every sample stored by file name, made unique case-insensitively)
//! and the export report as text. Every write is checked and atomic (`safe_write`).
//!
//! Boundary: `export_project`'s render plan (`flpexport::planRenders`, freezing
//! channels/inserts through `ExportJob`) needs the audio engine and `core/FlpExport`'s
//! plan/render song builders, which are not in this workspace's Rust core yet.
//! [`write_package`] takes the finished `.flp` bytes and the samples to pack; the caller
//! (the app's export pipeline) supplies them.
//!
//! `optionsFor`'s decisions are ported below ([`fl_factory_data`], [`folder_exists`],
//! [`sample_seconds`], [`PluginRecordCache`]); its machinery stays the caller's: `findFlStudio`
//! supplies the install dir candidate, the plugin host answers the record lookup, and an audio
//! reader probes a sample's (length, sample rate) — exactly the closures the C++ lambda fields
//! (`folderExists`, `sampleSeconds`, `pluginRecord`) are wired from.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lynx_core::song::channel::ForeignPlugin;
use lynx_core::song::{EffectKind, InstrumentKind, PluginRef, Song};
use lynx_formats::zip::{self, NewEntry};

/// What an FL Studio export did (the C++ `flpexport::Report` lists).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Exported exactly.
    pub exact: Vec<String>,
    /// Rendered to audio (option A).
    pub rendered: Vec<String>,
    /// Replaced by an FL plugin.
    pub substituted: Vec<String>,
    /// Left out.
    pub dropped: Vec<String>,
    /// Worth knowing.
    pub notes: Vec<String>,
}

/// What an FL Studio export wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Written {
    pub report: Report,
    /// Samples put in the package.
    pub samples: usize,
    /// Samples the project names that are not on this PC.
    pub missing: Vec<String>,
}

/// The FL Studio project's file name for `target` (`<name>.flp` inside the zip).
fn flp_name_in_zip(target: &Path) -> String {
    let stem = target.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = legal_file_name(&stem);
    format!("{stem}.flp")
}

/// FL's legal file name for a zip entry stem (JUCE `File::createLegalFileName` + trim):
/// characters that cannot be in a file name become "_", an empty result is "render".
pub fn legal_file_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim_end_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "render".to_string()
    } else {
        cleaned
    }
}

/// Unique-ifies a sample's file name inside the zip (FL's layout): the name, then
/// "name (2).ext", "name (3).ext"… — compared case-insensitively. `taken` holds the
/// lower-cased names already used; the chosen name is inserted.
pub fn unique_sample_name(taken: &mut BTreeSet<String>, file_name: &str) -> String {
    let mut name = file_name.to_string();
    if taken.insert(name.to_lowercase()) {
        return name;
    }
    let path = Path::new(file_name);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| file_name.to_string());
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut k = 2;
    loop {
        name = format!("{stem} ({k}){ext}");
        if taken.insert(name.to_lowercase()) {
            return name;
        }
        k += 1;
    }
}

/// The name `path` travels under inside the zip: its file name, made unique among `taken`.
/// (The C++ `options.samplePath` of `write`: the original path maps to this name, and a file
/// that is not there keeps its path and is reported missing.)
fn zip_sample_name(taken: &mut BTreeSet<String>, path: &Path) -> String {
    let file_name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned());
    unique_sample_name(taken, &file_name)
}

/// Writes `target` (`.flp`, or `.zip` with `zip = true`) from the finished FL project bytes
/// `flp_bytes` and the samples to pack (`(path on this PC, bytes)`). In a zip the samples are
/// stored by (unique) file name and counted in `written.samples`; a sample whose file is not
/// on this PC is passed as `None` bytes by the caller and reported in `written.missing`
/// instead of packed. The target is only replaced once complete.
pub fn write_package(flp_bytes: &[u8], samples: &[(PathBuf, Option<Vec<u8>>)], target: &Path, zip: bool, written: &mut Written) -> Result<(), String> {
    *written = Written::default();
    if flp_bytes.is_empty() {
        return Err("nothing to write".to_string());
    }
    if !zip {
        return crate::safe_write::write_data(target, flp_bytes);
    }
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut entries: Vec<NewEntry> = Vec::new();
    for (path, bytes) in samples {
        match bytes {
            Some(bytes) => {
                let name = zip_sample_name(&mut taken, path);
                entries.push(NewEntry { name, data: bytes.clone() });
                written.samples += 1;
            }
            None => {
                let shown = path.to_string_lossy().into_owned();
                if !written.missing.contains(&shown) {
                    written.missing.push(shown);
                }
            }
        }
    }
    entries.push(NewEntry { name: flp_name_in_zip(target), data: flp_bytes.to_vec() });
    let archive = zip::write(&entries)?;
    crate::safe_write::write_data(target, &archive)
}

/// Reads the samples `paths` names from disk (the ones that exist), for [`write_package`]:
/// each entry is `(path, Some(bytes))` when the file is there, `(path, None)` when it is not.
pub fn read_samples(paths: &[PathBuf]) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    paths
        .iter()
        .map(|p| {
            let bytes = if p.is_absolute() { std::fs::read(p).ok() } else { None };
            (p.clone(), bytes)
        })
        .collect()
}

/// The sample paths a song names (channels' sample paths), in song order, duplicates kept
/// out — what a zip package has to pack.
pub fn song_sample_paths(song: &Song) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for c in song.channels.iter() {
        if !c.sample_path.is_empty() {
            let p = PathBuf::from(&c.sample_path);
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// `flpexport::LynxOnly` (`core/FlpExport.h`): what to do with LYNX-only instruments and
/// inserts — `optionsFor`'s `mode` argument, passed through unchanged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LynxOnly {
    /// Option A: render to audio first.
    #[default]
    RenderAudio,
    /// Option B: substitute the nearest FL plugin where a clean mapping exists.
    Substitute,
}

/// `optionsFor`'s `flFactoryData` decision: FL's install folder (%FLStudioFactoryData%) when
/// `findFlStudio`'s candidate is a directory on this computer, else "" (no FL here).
pub fn fl_factory_data(install_dir: Option<&Path>) -> String {
    match install_dir {
        Some(dir) if dir.is_dir() => dir.to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

/// `optionsFor`'s `folderExists`: whether a folder exists on this computer — an absolute path
/// naming a directory (a Windows path is not absolute on Linux/macOS, so it reads as absent).
pub fn folder_exists(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute() && path.is_dir()
}

/// `optionsFor`'s `sampleSeconds`: a sample's length in seconds (0 = unknown). `probe` is the
/// format reader: `(lengthInSamples, sampleRate)` for a path it can read. A relative or missing
/// path, no reader, or a non-positive sample rate all read as 0.
pub fn sample_seconds(path: &str, probe: &dyn Fn(&Path) -> Option<(i64, f64)>) -> f64 {
    let path = Path::new(path);
    if !path.is_absolute() || !path.is_file() {
        return 0.0;
    }
    match probe(path) {
        Some((length_in_samples, sample_rate)) if sample_rate > 0.0 => length_in_samples as f64 / sample_rate,
        _ => 0.0,
    }
}

/// `optionsFor (host, mode, song)`: the plugin-record snapshot. The song's hosted plugins —
/// instrument channels and mixer insert effects — are looked up once, keyed by
/// `(id, state, instrument)`, and afterwards a record is answered only from that snapshot: a
/// plugin the song does not name reads as not known (`None`), never a fresh lookup. With no
/// host the C++ returns the base options (no record lookup at all); here that is simply not
/// building a cache.
#[derive(Clone, Debug, Default)]
pub struct PluginRecordCache {
    records: BTreeMap<(String, String, bool), Option<ForeignPlugin>>,
}

impl PluginRecordCache {
    pub fn new(song: &Song, lookup: &dyn Fn(&PluginRef, bool) -> Option<ForeignPlugin>) -> Self {
        let mut cache = Self::default();
        for channel in song.channels.iter() {
            if channel.instrument == InstrumentKind::Plugin {
                cache.look(&channel.plugin, true, lookup);
            }
        }
        for track in song.mixer.iter() {
            for effect in track.effects.iter() {
                if effect.kind == EffectKind::Plugin {
                    cache.look(&effect.plugin, false, lookup);
                }
            }
        }
        cache
    }

    fn look(&mut self, plugin: &PluginRef, instrument: bool, lookup: &dyn Fn(&PluginRef, bool) -> Option<ForeignPlugin>) {
        let key = (plugin.id.clone(), plugin.state.str().to_string(), instrument);
        self.records.entry(key).or_insert_with(|| lookup(plugin, instrument));
    }

    /// The snapshot's record for a hosted plugin (the C++ `pluginRecord` of the song overload).
    pub fn record(&self, plugin: &PluginRef, instrument: bool) -> Option<ForeignPlugin> {
        let key = (plugin.id.clone(), plugin.state.str().to_string(), instrument);
        self.records.get(&key).cloned().flatten()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }
}

/// The report as text (the headings in the UI's language when `translate` is given).
pub fn report_text(written: &Written, translate: Option<&dyn Fn(&str) -> String>) -> String {
    let t = |english: &str| -> String { translate.map(|f| f(english)).unwrap_or_else(|| english.to_string()) };
    let mut text = String::new();
    let mut section = |heading: &str, lines: &[String]| {
        if lines.is_empty() {
            return;
        }
        text.push_str(&format!("{} ({})\n", t(heading), lines.len()));
        for line in lines {
            text.push_str(&format!("  - {line}\n"));
        }
        text.push('\n');
    };
    section("Exported exactly", &written.report.exact);
    section("Rendered to audio", &written.report.rendered);
    section("Replaced by an FL plugin", &written.report.substituted);
    section("Left out", &written.report.dropped);
    section("Worth knowing", &written.report.notes);
    if !written.missing.is_empty() {
        text.push_str(&format!("{} ({})\n", t("Samples not on this PC"), written.missing.len()));
        for m in &written.missing {
            text.push_str(&format!("  - {m}\n"));
        }
    }
    text.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_formats::zip::Reader;
    use std::collections::BTreeSet as Set;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-flstudio-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unique_names_are_case_insensitive() {
        let mut taken = Set::new();
        assert_eq!(unique_sample_name(&mut taken, "Kick.wav"), "Kick.wav");
        assert_eq!(unique_sample_name(&mut taken, "KICK.wav"), "KICK (2).wav");
        assert_eq!(unique_sample_name(&mut taken, "kick.WAV"), "kick (3).WAV");
        assert_eq!(unique_sample_name(&mut taken, "snare"), "snare");
        assert_eq!(legal_file_name("  a/b:c  "), "a_b_c");
        assert_eq!(legal_file_name(""), "render");
    }

    #[test]
    fn writes_a_plain_flp_and_refuses_empty_bytes() {
        let dir = temp_dir("plain");
        let target = dir.join("Song.flp");
        let mut written = Written::default();
        write_package(b"FLP!", &[], &target, false, &mut written).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"FLP!");
        assert!(write_package(b"", &[], &target, false, &mut written).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"FLP!", "the target is untouched on failure");
    }

    #[test]
    fn writes_a_zip_with_the_samples_by_file_name() {
        let dir = temp_dir("zip");
        let samples = vec![
            (dir.join("a").join("Kick.wav"), Some(b"kick".to_vec())),
            (dir.join("b").join("kick.wav"), Some(b"kick2".to_vec())),
            (dir.join("gone").join("Snare.wav"), None),
        ];
        let target = dir.join("My Song.zip");
        let mut written = Written::default();
        write_package(b"FLPDATA", &samples, &target, true, &mut written).unwrap();
        assert_eq!(written.samples, 2);
        assert_eq!(written.missing, vec![samples[2].0.to_string_lossy().into_owned()]);
        let bytes = std::fs::read(&target).unwrap();
        let reader = Reader::open(&bytes).unwrap();
        let names: Vec<String> = reader.entries().iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, ["Kick.wav", "kick (2).wav", "My Song.flp"]);
        assert_eq!(reader.extract_name("My Song.flp", 1 << 20).unwrap(), b"FLPDATA");
        assert_eq!(reader.extract_name("kick (2).wav", 1 << 20).unwrap(), b"kick2");
    }

    #[test]
    fn read_samples_and_song_paths() {
        let dir = temp_dir("samples");
        let there = dir.join("here.wav");
        std::fs::write(&there, b"data").unwrap();
        let gone = dir.join("gone.wav");
        let read = read_samples(&[there.clone(), gone.clone(), PathBuf::from("relative.wav")]);
        assert_eq!(read[0].1.as_deref(), Some(&b"data"[..]));
        assert_eq!(read[1].1, None);
        assert_eq!(read[2].1, None, "a relative path is not on this PC by that name");

        let mut song = Song::default();
        song.channels.push(lynx_core::song::ChannelDef { sample_path: there.to_string_lossy().into_owned(), ..Default::default() });
        song.channels.push(lynx_core::song::ChannelDef { sample_path: there.to_string_lossy().into_owned(), ..Default::default() });
        song.channels.push(lynx_core::song::ChannelDef::default());
        assert_eq!(song_sample_paths(&song), vec![there]);
    }

    #[test]
    fn report_text_has_the_fl_headings() {
        let written = Written {
            report: Report {
                exact: vec!["3x Osc".into()],
                rendered: vec!["Channel 1 'Keys'".into()],
                substituted: vec!["Serum".into()],
                dropped: vec!["Something".into()],
                notes: vec!["a note".into()],
            },
            samples: 3,
            missing: vec!["C:\\samples\\gone.wav".into()],
        };
        let text = report_text(&written, None);
        assert!(text.starts_with("Exported exactly (1)\n  - 3x Osc\n"), "{text}");
        assert!(text.contains("Rendered to audio (1)\n  - Channel 1 'Keys'\n"));
        assert!(text.contains("Replaced by an FL plugin (1)\n  - Serum\n"));
        assert!(text.contains("Left out (1)\n  - Something\n"));
        assert!(text.contains("Worth knowing (1)\n  - a note\n"));
        assert!(text.contains("Samples not on this PC (1)\n  - C:\\samples\\gone.wav"));
        assert!(!text.ends_with('\n'));

        let translated = report_text(&written, Some(&|s| format!("[{s}]")));
        assert!(translated.starts_with("[Exported exactly] (1)"), "{translated}");

        assert_eq!(report_text(&Written::default(), None), "");
    }

    // optionsFor (FlStudioExport.cpp:22-42): factory data only for a real install dir,
    // folderExists only for an absolute directory, sampleSeconds gated as the lambda gates
    #[test]
    fn options_for_factory_folder_and_sample_decisions() {
        let dir = temp_dir("options");
        let file = dir.join("sample.wav");
        std::fs::write(&file, b"RIFF").unwrap();

        assert_eq!(fl_factory_data(Some(&dir)), dir.to_string_lossy().into_owned());
        assert_eq!(fl_factory_data(Some(&dir.join("missing"))), "");
        assert_eq!(fl_factory_data(Some(&file)), "", "a file is not an install folder");
        assert_eq!(fl_factory_data(None), "");
        assert_eq!(LynxOnly::default(), LynxOnly::RenderAudio);
        assert_ne!(LynxOnly::Substitute, LynxOnly::RenderAudio);

        assert!(folder_exists(dir.to_str().unwrap()));
        assert!(!folder_exists(file.to_str().unwrap()));
        assert!(!folder_exists("relative/dir"));
        assert!(!folder_exists(""));
        assert!(!folder_exists("C:\\Users\\someone\\Projects"));

        let probe = |path: &Path| {
            if path.ends_with("sample.wav") {
                Some((96_000, 48_000.0))
            } else {
                None
            }
        };
        assert_eq!(sample_seconds(file.to_str().unwrap(), &probe), 2.0);
        assert_eq!(sample_seconds("relative/sample.wav", &probe), 0.0);
        assert_eq!(sample_seconds(dir.join("gone.wav").to_str().unwrap(), &probe), 0.0);
        assert_eq!(sample_seconds(file.to_str().unwrap(), &|_| None), 0.0);
        assert_eq!(sample_seconds(file.to_str().unwrap(), &|_| Some((100, 0.0))), 0.0);
        assert_eq!(sample_seconds(file.to_str().unwrap(), &|_| Some((100, -44_100.0))), 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn plugin_ref(id: &str, state: &str) -> PluginRef {
        PluginRef { id: id.to_string(), state: state.into(), ..Default::default() }
    }

    // optionsFor (host, mode, song) (FlStudioExport.cpp:44-69): looked up once per
    // (id, state, instrument) from the song's plugin channels and insert effects, then
    // answered only from the snapshot
    #[test]
    fn plugin_record_cache_snapshots_the_song_once() {
        use lynx_core::song::channel::ForeignPluginFormat;
        use lynx_core::song::{ChannelDef, EffectSlot, MixerTrack};
        use std::cell::RefCell;

        let asked: RefCell<Vec<(String, String, bool)>> = RefCell::new(Vec::new());
        let record_a = ForeignPlugin { format: ForeignPluginFormat::Vst3, name: "A".into(), ..Default::default() };
        let lookup = |plugin: &PluginRef, instrument: bool| {
            asked.borrow_mut().push((plugin.id.clone(), plugin.state.str().to_string(), instrument));
            if plugin.id == "a" {
                Some(record_a.clone())
            } else {
                None
            }
        };

        let mut song = Song::default();
        song.channels.push(ChannelDef { instrument: InstrumentKind::Plugin, plugin: plugin_ref("a", "s1"), ..Default::default() });
        song.channels.push(ChannelDef { instrument: InstrumentKind::Plugin, plugin: plugin_ref("a", "s1"), ..Default::default() }); // duplicate key
        song.channels.push(ChannelDef { instrument: InstrumentKind::Synth, plugin: plugin_ref("z", "s9"), ..Default::default() });
        let mut track = MixerTrack::default();
        track.effects.push(EffectSlot { kind: EffectKind::Plugin, plugin: plugin_ref("b", "s2"), ..Default::default() });
        track.effects.push(EffectSlot { kind: EffectKind::Eq, plugin: plugin_ref("y", "s8"), ..Default::default() });
        song.mixer.push(track);

        let cache = PluginRecordCache::new(&song, &lookup);
        assert_eq!(
            asked.borrow().clone(),
            vec![
                ("a".to_string(), "s1".to_string(), true),
                ("b".to_string(), "s2".to_string(), false),
            ],
            "each plugin key looked up once, channels then inserts, non-plugins skipped"
        );
        assert_eq!(cache.len(), 2);

        assert_eq!(cache.record(&plugin_ref("a", "s1"), true), Some(record_a.clone()));
        assert_eq!(cache.record(&plugin_ref("b", "s2"), false), None, "the snapshot holds the host's None");
        assert_eq!(cache.record(&plugin_ref("a", "s1"), false), None, "the other slot of the same plugin is not in the snapshot");
        assert_eq!(cache.record(&plugin_ref("never", "asked"), true), None);
        assert_eq!(asked.borrow().len(), 2, "record() never looks anything up");
    }
}
