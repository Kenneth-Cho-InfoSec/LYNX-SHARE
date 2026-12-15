//! Export to FL Studio: the file side. Port of `src/engine/FlStudioExport.{h,cpp}` — the
//! package writing (a `.flp` next to the samples it names, or FL's "Zipped loop package": one
//! `.zip` with the `.flp` and every sample stored by file name, made unique case-insensitively)
//! and the export report as text. Every write is checked and atomic (`safe_write`).
//!
//! [`export_project`] is the whole render-plan orchestration (`planRenders`, per-channel /
//! per-insert renders, their names and tail length, applying them, then writing); the audio
//! engine and `core/FlpExport`'s plan/render song builders are the caller's [`RenderHost`],
//! and the final package is its [`ProjectWriter`]. [`write_project`] is `write`: the
//! [`SamplePathMap`] (a zip's unique sample names, missing paths) handed to [`ExportFlp`], then
//! the package from [`PackageWriter`] (on Windows a plain export gets backslash paths). The
//! concrete `exportFlp` and file writes are the caller's.
//!
//! `optionsFor`'s decisions are ported below ([`fl_factory_data`], [`folder_exists`],
//! [`sample_seconds`], [`PluginRecordCache`]); its machinery stays the caller's: `findFlStudio`
//! supplies the install dir candidate, the plugin host answers the record lookup, and an audio
//! reader probes a sample's (length, sample rate) — exactly the closures the C++ lambda fields
//! (`folderExists`, `sampleSeconds`, `pluginRecord`) are wired from.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lynx_core::song::channel::ForeignPlugin;
use lynx_core::song::meter::PPQ;
use lynx_core::song::{EffectKind, InstrumentKind, PluginRef, Song};
use lynx_formats::zip::{self, NewEntry};

use crate::flstudio::Platform;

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

// --- write (the sample-path mapping) -------------------------------------------------------------------------------

/// The file checks `write`'s sample-path mapping makes (`juce::File`).
pub trait SampleFiles {
    fn is_absolute(&self, path: &str) -> bool;
    fn exists_as_file(&self, path: &str) -> bool;
}

/// The path mapping a zipped export gives `exportFlp`: every sample by its file name, made
/// unique case-insensitively; a path that is not an absolute file stays as it is and is
/// reported missing. A path asked twice keeps its first name (the C++ `inside` map and
/// `taken` set).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SamplePathMap {
    inside: BTreeMap<String, String>,
    taken: BTreeSet<String>,
    missing: Vec<String>,
}

impl SamplePathMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// The name `path` travels under, asking `files` only for a path not seen before.
    pub fn path_for(&mut self, path: &str, files: &dyn SampleFiles) -> String {
        if let Some(name) = self.inside.get(path) {
            return name.clone();
        }
        if !files.is_absolute(path) || !files.exists_as_file(path) {
            if !self.missing.contains(&path.to_string()) {
                self.missing.push(path.to_string());
            }
            return path.to_string();
        }
        let file_name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
        let name = unique_sample_name(&mut self.taken, &file_name);
        self.inside.insert(path.to_string(), name.clone());
        name
    }

    /// Original path → name in the package, in original-path order (the C++ `std::map`).
    pub fn inside(&self) -> &BTreeMap<String, String> {
        &self.inside
    }

    /// Paths that are not on this PC, in the order first asked, each once.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }
}

/// The path a plain (not zipped) export writes: unchanged, except that Windows uses its own
/// separator (the C++ `#if JUCE_WINDOWS` branch). No file is checked here.
pub fn plain_sample_path(path: &str, platform: Platform) -> String {
    if platform == Platform::Windows {
        path.replace('/', "\\")
    } else {
        path.to_string()
    }
}

/// `flpexport::exportFlp`: the project bytes for a song whose sample paths are `sample_path`'s.
pub trait ExportFlp {
    fn export_flp(&self, song: &Song, sample_path: &mut dyn FnMut(&str) -> String, report: &mut Report) -> Vec<u8>;
}

/// The final writes of `write`: the `.flp` alone, or the zip with its samples and the project.
pub trait PackageWriter {
    fn write_data(&self, target: &Path, bytes: &[u8]) -> Result<(), String>;
    /// `entries` are (path on this PC, name in the zip), in order; `flp_name` is the project.
    fn write_zip(&self, target: &Path, entries: &[(String, String)], flp_name: &str, flp: &[u8]) -> Result<(), String>;
}

fn not_written(why: &str, target: &Path) -> String {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| target.to_string_lossy().into_owned());
    format!("Not written: {why}. {name} was not changed.")
}

/// The whole `write`: the sample-path mapping, the project bytes from `exporter`, then the
/// package from `writer`. `written` is reset; the report is the exporter's, the sample count and
/// missing paths are the zip's.
#[allow(clippy::too_many_arguments)]
pub fn write_project(
    song: &Song,
    target: &Path,
    zip: bool,
    platform: Platform,
    files: &dyn SampleFiles,
    exporter: &dyn ExportFlp,
    writer: &dyn PackageWriter,
    written: &mut Written,
    error: &mut String,
) -> bool {
    *written = Written::default();
    let bytes = if zip {
        let mut paths = SamplePathMap::new();
        let mut sample_path = |path: &str| paths.path_for(path, files);
        let bytes = exporter.export_flp(song, &mut sample_path, &mut written.report);
        written.missing = paths.missing().to_vec();
        if !bytes.is_empty() {
            let entries: Vec<(String, String)> = paths.inside().iter().map(|(original, name)| (original.clone(), name.clone())).collect();
            written.samples = entries.len();
            if let Err(why) = writer.write_zip(target, &entries, &flp_name_in_zip(target), &bytes) {
                *error = not_written(&why, target);
                return false;
            }
        }
        bytes
    } else {
        let mut sample_path = |path: &str| plain_sample_path(path, platform);
        exporter.export_flp(song, &mut sample_path, &mut written.report)
    };
    if bytes.is_empty() {
        *error = "nothing to write".to_string();
        return false;
    }
    if !zip {
        if let Err(why) = writer.write_data(target, &bytes) {
            *error = not_written(&why, target);
            return false;
        }
    }
    true
}

// --- exportProject (option A's render plan) -----------------------------------------------------------------------

/// What `flpexport::planRenders` asks to render (`core/FlpExport.h` RenderPlan): channels frozen
/// to audio clips, inserts bounced downstream first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderPlan {
    pub channels: Vec<usize>,
    pub inserts: Vec<usize>,
}

impl RenderPlan {
    pub fn empty(&self) -> bool {
        self.channels.is_empty() && self.inserts.is_empty()
    }
}

/// One render's settings: a 32-bit float WAV and the tail after the song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSettings {
    pub sample_rate: f64,
    pub tail_seconds: f64,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self { sample_rate: 44_100.0, tail_seconds: 4.0 }
    }
}

/// One render of `exportProject`: a channel (frozen) or an insert (bounced), its name and file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub channel: bool,
    pub index: usize,
    pub name: String,
    pub wav: PathBuf,
}

impl Job {
    /// "Channel 1 'Lead'" / "Insert 2 'Drums'" (the C++ label).
    pub fn label(&self) -> String {
        let what = if self.channel { format!("Channel {}", self.index + 1) } else { format!("Insert {}", self.index) };
        if self.name.is_empty() {
            what
        } else {
            format!("{what} '{}'", self.name)
        }
    }

    /// The file stem the C++ `wavFor` asks for: the legal file name of the label, never empty.
    pub fn file_stem(&self) -> String {
        let raw = if self.channel {
            format!("Channel {}{}", self.index + 1, if self.name.is_empty() { String::new() } else { format!(" {}", self.name) })
        } else {
            format!("Insert {}{}", self.index, if self.name.is_empty() { String::new() } else { format!(" {}", self.name) })
        };
        legal_file_name(&raw)
    }
}

/// The render side of `exportProject`: the audio engine and `core/FlpExport`'s song builders and
/// apply functions. The C++ calls them directly; here they are the caller's.
pub trait RenderHost {
    /// `freeze::thawed`: FL gets the project unfrozen.
    fn thawed(&self, project: &Song) -> Song;
    fn plan_renders(&self, song: &Song) -> RenderPlan;
    /// `makeExportSong`: the song's music length in ticks.
    fn make_export_song(&self, song: &Song) -> i64;
    fn tempo_at(&self, song: &Song, ticks: f64) -> f64;
    fn make_freeze_song(&self, song: &Song, channel: usize) -> Song;
    fn make_insert_render_song(&self, song: &Song, insert: usize) -> Song;
    fn apply_channel_render(&self, song: &mut Song, channel: usize, wav: &Path, length: i64, report: &mut Report);
    /// The new insert, or -1 when the mixer is full.
    fn apply_insert_render(&self, song: &mut Song, insert: usize, wav: &Path, length: i64, report: &mut Report) -> i32;
    /// One render; `progress` is 0..1 and returns false to cancel. Fills `error` on failure.
    fn render(&self, song: &Song, settings: &RenderSettings, wav: &Path, progress: &mut dyn FnMut(f64) -> bool, error: &mut String) -> bool;
    fn create_dir(&self, dir: &Path) -> bool;
    /// `getNonexistentChildFile`: an unused `<base><extension>` in `dir`.
    fn next_child_file(&self, dir: &Path, base: &str, extension: &str) -> PathBuf;
}

/// The final package writing (`flstudio::write`): the `.flp`, or the zip with its samples.
pub trait ProjectWriter {
    fn write(&self, song: &Song, target: &Path, zip: bool, written: &mut Written, error: &mut String) -> bool;
}

/// The whole export (`exportProject`): with option A every channel and insert of the render plan
/// is rendered into `render_dir` (the channel / insert name, unique), the renders applied to a
/// copy of the song, then `target` written by `writer`. `progress` (0..1, what is being done)
/// returns false to cancel. The renders' lines lead `written.report.rendered`.
#[allow(clippy::too_many_arguments)]
pub fn export_project<R: RenderHost, W: ProjectWriter>(
    project: &Song,
    target: &Path,
    zip: bool,
    render_dir: &Path,
    sample_rate: f64,
    renderer: &R,
    writer: &W,
    mut progress: Option<&mut dyn FnMut(f64, &str) -> bool>,
    written: &mut Written,
    error: &mut String,
) -> bool {
    let song = renderer.thawed(project);
    let plan = renderer.plan_renders(&song);
    let mut out = song.clone();
    let mut rendered = Report::default();
    let mut jobs: Vec<Job> = Vec::new();

    if !plan.empty() {
        if !renderer.create_dir(render_dir) {
            *error = format!("could not create {}", render_dir.display());
            return false;
        }
        let settings = RenderSettings {
            sample_rate: if sample_rate > 0.0 { sample_rate } else { 44_100.0 },
            tail_seconds: 4.0,
        };
        let music_ticks = renderer.make_export_song(&song);
        let length = music_ticks + (settings.tail_seconds * renderer.tempo_at(&song, music_ticks as f64) * PPQ as f64 / 60.0) as i64;

        for &channel in &plan.channels {
            jobs.push(Job { channel: true, index: channel, name: song.channels[channel].name.clone(), wav: PathBuf::new() });
        }
        for &insert in &plan.inserts {
            jobs.push(Job { channel: false, index: insert, name: song.mixer[insert].name.clone(), wav: PathBuf::new() });
        }

        for i in 0..jobs.len() {
            let (channel, index) = (jobs[i].channel, jobs[i].index);
            let label = jobs[i].label();
            let denominator = (jobs.len() + 1) as f64;
            if let Some(cb) = progress.as_deref_mut() {
                if !cb(i as f64 / denominator, &label) {
                    return false;
                }
            }
            let wav = renderer.next_child_file(render_dir, &jobs[i].file_stem(), ".wav");
            jobs[i].wav = wav.clone();
            let render_song = if channel { renderer.make_freeze_song(&song, index) } else { renderer.make_insert_render_song(&song, index) };
            let base = i as f64 / denominator;
            let mut job_progress = |p: f64| -> bool {
                match progress.as_deref_mut() {
                    Some(cb) => cb(base + p / denominator, &label),
                    None => true,
                }
            };
            if !renderer.render(&render_song, &settings, &wav, &mut job_progress, error) {
                if error.is_empty() {
                    *error = "cancelled".to_string();
                }
                return false;
            }
        }

        for job in &jobs {
            if job.channel {
                renderer.apply_channel_render(&mut out, job.index, &job.wav, length, &mut rendered);
            } else if renderer.apply_insert_render(&mut out, job.index, &job.wav, length, &mut rendered) < 0 {
                rendered.notes.push(format!("Insert {}: the mixer is full, its render was not added", job.index));
            }
        }
    }

    let fraction = if plan.empty() { 0.5 } else { jobs.len() as f64 / (jobs.len() + 1) as f64 };
    if let Some(cb) = progress.as_deref_mut() {
        if !cb(fraction, "FL Studio project") {
            return false;
        }
    }
    if !writer.write(&out, target, zip, written, error) {
        return false;
    }
    // the renders' lines lead the report
    let mut lines = rendered.rendered;
    lines.extend(std::mem::take(&mut written.report.rendered));
    written.report.rendered = lines;
    written.report.notes.extend(rendered.notes);
    true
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

    // exportProject (FlStudioExport.cpp): the render side and the package writer as fakes
    use std::cell::{Cell, RefCell};
    use lynx_core::song::{ChannelDef, MixerTrack};

    #[derive(Default)]
    struct FakeRender {
        plan: RenderPlan,
        freeze: RefCell<Vec<usize>>,
        insert: RefCell<Vec<usize>>,
        renders: RefCell<Vec<(PathBuf, RenderSettings)>>,
        applied_channels: RefCell<Vec<(usize, PathBuf, i64)>>,
        applied_inserts: RefCell<Vec<(usize, PathBuf, i64)>>,
        created: RefCell<Vec<PathBuf>>,
        taken: RefCell<BTreeSet<PathBuf>>,
        thawed: Cell<usize>,
        plan_bpm: RefCell<f64>,
        music_ticks: i64,
        tempo: f64,
        fail_at: Option<usize>,
        render_error: String,
        insert_full: bool,
        dir_ok: bool,
    }

    impl RenderHost for FakeRender {
        fn thawed(&self, project: &Song) -> Song {
            self.thawed.set(self.thawed.get() + 1);
            let mut song = project.clone();
            song.bpm = 77.0;
            song
        }
        fn plan_renders(&self, song: &Song) -> RenderPlan {
            *self.plan_bpm.borrow_mut() = song.bpm;
            self.plan.clone()
        }
        fn make_export_song(&self, _song: &Song) -> i64 {
            self.music_ticks
        }
        fn tempo_at(&self, _song: &Song, _ticks: f64) -> f64 {
            self.tempo
        }
        fn make_freeze_song(&self, song: &Song, channel: usize) -> Song {
            self.freeze.borrow_mut().push(channel);
            let mut s = song.clone();
            s.bpm = 100.0 + channel as f64;
            s
        }
        fn make_insert_render_song(&self, song: &Song, insert: usize) -> Song {
            self.insert.borrow_mut().push(insert);
            let mut s = song.clone();
            s.bpm = 200.0 + insert as f64;
            s
        }
        fn apply_channel_render(&self, song: &mut Song, channel: usize, wav: &Path, length: i64, report: &mut Report) {
            self.applied_channels.borrow_mut().push((channel, wav.to_path_buf(), length));
            report.rendered.push(format!("channel {channel}"));
            song.bpm = 321.0;
        }
        fn apply_insert_render(&self, song: &mut Song, insert: usize, wav: &Path, length: i64, report: &mut Report) -> i32 {
            self.applied_inserts.borrow_mut().push((insert, wav.to_path_buf(), length));
            report.rendered.push(format!("insert {insert}"));
            song.bpm = 654.0;
            if self.insert_full {
                -1
            } else {
                insert as i32
            }
        }
        fn render(&self, _song: &Song, settings: &RenderSettings, wav: &Path, progress: &mut dyn FnMut(f64) -> bool, error: &mut String) -> bool {
            let index = self.renders.borrow().len();
            self.renders.borrow_mut().push((wav.to_path_buf(), *settings));
            if !progress(0.5) {
                return false;
            }
            if self.fail_at == Some(index) {
                *error = self.render_error.clone();
                return false;
            }
            true
        }
        fn create_dir(&self, dir: &Path) -> bool {
            self.created.borrow_mut().push(dir.to_path_buf());
            self.dir_ok
        }
        fn next_child_file(&self, dir: &Path, base: &str, extension: &str) -> PathBuf {
            let mut path = dir.join(format!("{base}{extension}"));
            let mut k = 2;
            while self.taken.borrow().contains(&path) {
                path = dir.join(format!("{base} ({k}){extension}"));
                k += 1;
            }
            self.taken.borrow_mut().insert(path.clone());
            path
        }
    }

    #[derive(Default)]
    struct FakeWriter {
        calls: RefCell<Vec<(PathBuf, bool, f64)>>,
        rendered: Vec<String>,
        notes: Vec<String>,
        fail: bool,
    }

    impl ProjectWriter for FakeWriter {
        fn write(&self, song: &Song, target: &Path, zip: bool, written: &mut Written, error: &mut String) -> bool {
            self.calls.borrow_mut().push((target.to_path_buf(), zip, song.bpm));
            *written = Written::default();
            written.report.rendered = self.rendered.clone();
            written.report.notes = self.notes.clone();
            if self.fail {
                *error = "write failed".to_string();
                false
            } else {
                true
            }
        }
    }

    fn export_song() -> Song {
        let mut song = Song::default();
        song.channels.push(ChannelDef { name: "Keys".into(), ..Default::default() });
        song.channels.push(ChannelDef { name: "Lead".into(), ..Default::default() });
        song.mixer.push(MixerTrack::default());
        song.mixer.push(MixerTrack { name: "Bass".into(), ..Default::default() });
        song.mixer.push(MixerTrack { name: "Drums".into(), ..Default::default() });
        song
    }

    fn renderer() -> FakeRender {
        FakeRender {
            plan: RenderPlan { channels: vec![1], inserts: vec![2] },
            music_ticks: 960,
            tempo: 120.0,
            dir_ok: true,
            ..FakeRender::default()
        }
    }

    // exportProject: the plan's channels then inserts, each rendered with its name and a legal
    // unique file, the settings, the tail length, then applied before the write
    #[test]
    fn export_project_renders_the_plan_and_writes_it() {
        let song = export_song();
        let render = renderer();
        let writer = FakeWriter { rendered: vec!["writer render".into()], notes: vec!["writer note".into()], ..FakeWriter::default() };
        let mut stops: Vec<(f64, String)> = Vec::new();
        let mut progress = |p: f64, what: &str| {
            stops.push((p, what.to_string()));
            true
        };
        let mut written = Written::default();
        let mut error = String::new();
        assert!(export_project(
            &song,
            Path::new("/out/Song.zip"),
            true,
            Path::new("/renders"),
            48_000.0,
            &render,
            &writer,
            Some(&mut progress),
            &mut written,
            &mut error,
        ));
        assert_eq!(error, "");
        assert_eq!(render.thawed.get(), 1);
        assert_eq!(*render.plan_bpm.borrow(), 77.0, "the plan sees the thawed song");
        assert_eq!(*render.freeze.borrow(), vec![1]);
        assert_eq!(*render.insert.borrow(), vec![2]);
        assert_eq!(render.created.borrow().clone(), vec![PathBuf::from("/renders")]);

        let renders = render.renders.borrow().clone();
        assert_eq!(renders.len(), 2);
        assert_eq!(renders[0].0, PathBuf::from("/renders/Channel 2 Lead.wav"));
        assert_eq!(renders[1].0, PathBuf::from("/renders/Insert 2 Drums.wav"));
        assert_eq!(renders[0].1, RenderSettings { sample_rate: 48_000.0, tail_seconds: 4.0 });

        // 960 ticks + 4 s at 120 BPM (960 PPQ)
        let length = 960 + (4.0 * 120.0 * PPQ as f64 / 60.0) as i64;
        assert_eq!(*render.applied_channels.borrow(), vec![(1, PathBuf::from("/renders/Channel 2 Lead.wav"), length)]);
        assert_eq!(*render.applied_inserts.borrow(), vec![(2, PathBuf::from("/renders/Insert 2 Drums.wav"), length)]);

        // applied before the write: the insert's apply set the bpm
        assert_eq!(writer.calls.borrow().clone(), vec![(PathBuf::from("/out/Song.zip"), true, 654.0)]);
        assert_eq!(written.report.rendered, vec!["channel 1", "insert 2", "writer render"]);
        assert_eq!(written.report.notes, vec!["writer note"]);

        // i/(jobs+1), the render's own 0.5 mapped into that slot, then the project
        let want = [(0.0, "Channel 2 'Lead'"), (1.0 / 6.0, "Channel 2 'Lead'"), (1.0 / 3.0, "Insert 2 'Drums'"), (0.5, "Insert 2 'Drums'"), (2.0 / 3.0, "FL Studio project")];
        assert_eq!(stops.len(), want.len());
        for ((got, got_what), (p, what)) in stops.iter().zip(want) {
            assert!((got - p).abs() < 1e-12, "{got} != {p}");
            assert_eq!(got_what, what);
        }
    }

    // exportProject: no plan = no render folder, half-way progress, the writer still runs
    #[test]
    fn export_project_without_a_plan_skips_the_render() {
        let song = export_song();
        let render = FakeRender { plan: RenderPlan::default(), ..renderer() };
        let writer = FakeWriter::default();
        let mut stops = Vec::new();
        let mut progress = |p: f64, what: &str| {
            stops.push((p, what.to_string()));
            true
        };
        let mut written = Written::default();
        let mut error = String::new();
        assert!(export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 0.0, &render, &writer, Some(&mut progress), &mut written, &mut error));
        assert!(render.created.borrow().is_empty());
        assert!(render.renders.borrow().is_empty());
        assert_eq!(stops, vec![(0.5, "FL Studio project".to_string())]);
        assert_eq!(writer.calls.borrow().len(), 1);
    }

    // exportProject: a render that fails with no error is "cancelled"; nothing is applied or written
    #[test]
    fn a_failed_render_stops_the_export() {
        let song = export_song();
        let render = FakeRender { fail_at: Some(0), ..renderer() };
        let writer = FakeWriter::default();
        let mut written = Written::default();
        let mut error = String::new();
        assert!(!export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, None, &mut written, &mut error));
        assert_eq!(error, "cancelled");
        assert!(render.applied_channels.borrow().is_empty());
        assert!(writer.calls.borrow().is_empty());

        let render = FakeRender { fail_at: Some(1), render_error: "disk full".into(), ..renderer() };
        let mut error = String::new();
        assert!(!export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, None, &mut written, &mut error));
        assert_eq!(error, "disk full");
    }

    // exportProject: the caller's progress can cancel before the render and at the end
    #[test]
    fn progress_cancels_the_export() {
        let song = export_song();
        let render = renderer();
        let writer = FakeWriter::default();
        let mut written = Written::default();
        let mut error = String::new();
        let mut first = |_: f64, _: &str| false;
        assert!(!export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, Some(&mut first), &mut written, &mut error));
        assert!(render.renders.borrow().is_empty());
        assert!(writer.calls.borrow().is_empty());
        assert_eq!(error, "");

        // the final "FL Studio project" stop
        let mut last = |_: f64, what: &str| what != "FL Studio project";
        assert!(!export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, Some(&mut last), &mut written, &mut error));
        assert_eq!(render.renders.borrow().len(), 2);
        assert!(writer.calls.borrow().is_empty());
    }

    // exportProject: a full mixer is a note, appended after the writer's
    #[test]
    fn a_full_mixer_is_reported() {
        let song = export_song();
        let render = FakeRender { insert_full: true, ..renderer() };
        let writer = FakeWriter { notes: vec!["writer note".into()], ..FakeWriter::default() };
        let mut written = Written::default();
        let mut error = String::new();
        assert!(export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, None, &mut written, &mut error));
        assert_eq!(written.report.notes, vec!["writer note", "Insert 2: the mixer is full, its render was not added"]);
    }

    // exportProject: no render folder and a writer failure
    #[test]
    fn folder_and_writer_failures_are_reported() {
        let song = export_song();
        let render = FakeRender { dir_ok: false, ..renderer() };
        let writer = FakeWriter::default();
        let mut written = Written::default();
        let mut error = String::new();
        assert!(!export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, None, &mut written, &mut error));
        assert_eq!(error, "could not create /renders");
        assert!(render.renders.borrow().is_empty());

        let render = renderer();
        let writer = FakeWriter { fail: true, ..FakeWriter::default() };
        let mut error = String::new();
        assert!(!export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, None, &mut written, &mut error));
        assert_eq!(error, "write failed");
    }

    // the C++ wavFor: the legal file name of the label, "" name too, unique in the folder
    #[test]
    fn job_file_names_are_legal_and_unique() {
        let job = Job { channel: true, index: 0, name: "a/b:c".into(), wav: PathBuf::new() };
        assert_eq!(job.label(), "Channel 1 'a/b:c'");
        assert_eq!(job.file_stem(), "Channel 1 a_b_c");
        let job = Job { channel: false, index: 3, name: String::new(), wav: PathBuf::new() };
        assert_eq!(job.label(), "Insert 3");
        assert_eq!(job.file_stem(), "Insert 3");
        let job = Job { channel: true, index: 0, name: String::new(), wav: PathBuf::new() };
        assert_eq!(job.file_stem(), "Channel 1");

        let song = export_song();
        let render = FakeRender { plan: RenderPlan { channels: vec![0, 0], inserts: vec![] }, ..renderer() };
        let writer = FakeWriter::default();
        let mut written = Written::default();
        let mut error = String::new();
        assert!(export_project(&song, Path::new("/out/Song.flp"), false, Path::new("/renders"), 44_100.0, &render, &writer, None, &mut written, &mut error));
        let names: Vec<PathBuf> = render.renders.borrow().iter().map(|r| r.0.clone()).collect();
        assert_eq!(names, vec![PathBuf::from("/renders/Channel 1 Keys.wav"), PathBuf::from("/renders/Channel 1 Keys (2).wav")]);
    }

    // write (FlStudioExport.cpp): the zip's sample-path mapping
    struct FakeFiles {
        absolute: Vec<String>,
        existing: BTreeSet<String>,
    }

    impl SampleFiles for FakeFiles {
        fn is_absolute(&self, path: &str) -> bool {
            self.absolute.iter().any(|a| path.starts_with(a))
        }
        fn exists_as_file(&self, path: &str) -> bool {
            self.existing.contains(path)
        }
    }

    fn files() -> FakeFiles {
        FakeFiles {
            absolute: vec!["/a/".into(), "/b/".into(), "C:/".into()],
            existing: ["/a/Kick.wav", "/b/kick.wav", "C:/VST/Clap.wav"].iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn sample_paths_are_unique_and_missing_ones_are_kept() {
        let files = files();
        let mut map = SamplePathMap::new();
        assert_eq!(map.path_for("/a/Kick.wav", &files), "Kick.wav");
        assert_eq!(map.path_for("/b/kick.wav", &files), "kick (2).wav");
        assert_eq!(map.path_for("/a/Kick.wav", &files), "Kick.wav", "the same path keeps its name");
        assert_eq!(map.path_for("relative.wav", &files), "relative.wav");
        assert_eq!(map.path_for("/a/gone.wav", &files), "/a/gone.wav");
        assert_eq!(map.path_for("relative.wav", &files), "relative.wav", "a missing path is listed once");
        assert_eq!(map.missing(), ["relative.wav", "/a/gone.wav"]);
        assert_eq!(map.inside().keys().collect::<Vec<_>>(), ["/a/Kick.wav", "/b/kick.wav"]);
    }

    #[test]
    fn the_plain_path_is_only_changed_on_windows() {
        assert_eq!(plain_sample_path("C:/samples/Kick.wav", Platform::Windows), "C:\\samples\\Kick.wav");
        assert_eq!(plain_sample_path("C:/samples/Kick.wav", Platform::Linux), "C:/samples/Kick.wav");
        assert_eq!(plain_sample_path("C:/samples/Kick.wav", Platform::Mac), "C:/samples/Kick.wav");
    }

    struct FakeExporter {
        ask: Vec<String>,
        bytes: Vec<u8>,
        seen: RefCell<Vec<(String, String)>>,
    }

    impl FakeExporter {
        fn new(ask: &[&str], bytes: &[u8]) -> Self {
            Self { ask: ask.iter().map(|s| s.to_string()).collect(), bytes: bytes.to_vec(), seen: RefCell::new(Vec::new()) }
        }
    }

    impl ExportFlp for FakeExporter {
        fn export_flp(&self, _song: &Song, sample_path: &mut dyn FnMut(&str) -> String, report: &mut Report) -> Vec<u8> {
            report.exact.push("exported".into());
            for path in &self.ask {
                self.seen.borrow_mut().push((path.clone(), sample_path(path)));
            }
            self.bytes.clone()
        }
    }

    #[derive(Default)]
    struct FakePackageWriter {
        data: RefCell<Vec<(PathBuf, Vec<u8>)>>,
        zips: RefCell<Vec<(PathBuf, Vec<(String, String)>, String, Vec<u8>)>>,
        fail: Option<String>,
    }

    impl PackageWriter for FakePackageWriter {
        fn write_data(&self, target: &Path, bytes: &[u8]) -> Result<(), String> {
            if let Some(why) = &self.fail {
                return Err(why.clone());
            }
            self.data.borrow_mut().push((target.to_path_buf(), bytes.to_vec()));
            Ok(())
        }
        fn write_zip(&self, target: &Path, entries: &[(String, String)], flp_name: &str, flp: &[u8]) -> Result<(), String> {
            if let Some(why) = &self.fail {
                return Err(why.clone());
            }
            self.zips.borrow_mut().push((target.to_path_buf(), entries.to_vec(), flp_name.to_string(), flp.to_vec()));
            Ok(())
        }
    }

    // write: the zip gets the unique sample names and the project, the counts, the missing list,
    // and the exporter's report survives
    #[test]
    fn write_zipped_package_uses_the_mapping() {
        let files = files();
        let exporter = FakeExporter::new(&["/a/Kick.wav", "/b/kick.wav", "/a/Kick.wav", "relative.wav"], b"FLP!");
        let writer = FakePackageWriter::default();
        let mut written = Written::default();
        let mut error = String::new();
        assert!(write_project(
            &Song::default(),
            Path::new("/out/My Song.zip"),
            true,
            Platform::Linux,
            &files,
            &exporter,
            &writer,
            &mut written,
            &mut error,
        ));
        assert_eq!(error, "");
        assert_eq!(
            exporter.seen.borrow().clone(),
            vec![
                ("/a/Kick.wav".to_string(), "Kick.wav".to_string()),
                ("/b/kick.wav".to_string(), "kick (2).wav".to_string()),
                ("/a/Kick.wav".to_string(), "Kick.wav".to_string()),
                ("relative.wav".to_string(), "relative.wav".to_string()),
            ]
        );
        let zips = writer.zips.borrow();
        assert_eq!(zips.len(), 1);
        assert_eq!(zips[0].0, PathBuf::from("/out/My Song.zip"));
        assert_eq!(zips[0].1, vec![("/a/Kick.wav".to_string(), "Kick.wav".to_string()), ("/b/kick.wav".to_string(), "kick (2).wav".to_string())]);
        assert_eq!(zips[0].2, "My Song.flp");
        assert_eq!(zips[0].3, b"FLP!");
        assert!(writer.data.borrow().is_empty());
        assert_eq!(written.samples, 2, "the project is not a sample");
        assert_eq!(written.missing, ["relative.wav"]);
        assert_eq!(written.report.exact, ["exported"]);
    }

    // write: a plain file is one data write, and Windows gets backslashes in the paths
    #[test]
    fn write_plain_file_and_windows_paths() {
        let files = files();
        let exporter = FakeExporter::new(&["C:/VST/Clap.wav"], b"FLP");
        let writer = FakePackageWriter::default();
        let mut written = Written::default();
        let mut error = String::new();
        assert!(write_project(&Song::default(), Path::new("/out/Song.flp"), false, Platform::Windows, &files, &exporter, &writer, &mut written, &mut error));
        assert_eq!(exporter.seen.borrow().clone(), vec![("C:/VST/Clap.wav".to_string(), "C:\\VST\\Clap.wav".to_string())]);
        assert_eq!(writer.data.borrow().clone(), vec![(PathBuf::from("/out/Song.flp"), b"FLP".to_vec())]);
        assert!(writer.zips.borrow().is_empty());
        assert_eq!(written.missing, Vec::<String>::new());
    }

    // write: no project bytes = "nothing to write", and no package
    #[test]
    fn write_refuses_empty_project_bytes() {
        let files = files();
        let writer = FakePackageWriter::default();
        for zip in [false, true] {
            let exporter = FakeExporter::new(&["/a/Kick.wav"], b"");
            let mut written = Written::default();
            let mut error = String::new();
            assert!(!write_project(&Song::default(), Path::new("/out/Song.flp"), zip, Platform::Linux, &files, &exporter, &writer, &mut written, &mut error));
            assert_eq!(error, "nothing to write");
            assert!(writer.data.borrow().is_empty());
            assert!(writer.zips.borrow().is_empty());
        }
    }

    // write: a failed write keeps its reason and names the untouched target
    #[test]
    fn write_failures_are_reported() {
        let files = files();
        let exporter = FakeExporter::new(&[], b"FLP");
        let writer = FakePackageWriter { fail: Some("disk full".into()), ..FakePackageWriter::default() };
        let mut written = Written::default();
        let mut error = String::new();
        assert!(!write_project(&Song::default(), Path::new("/out/Song.flp"), false, Platform::Linux, &files, &exporter, &writer, &mut written, &mut error));
        assert_eq!(error, "Not written: disk full. Song.flp was not changed.");
        let mut error = String::new();
        assert!(!write_project(&Song::default(), Path::new("/out/a:b.zip"), true, Platform::Linux, &files, &exporter, &writer, &mut written, &mut error));
        assert_eq!(error, "Not written: disk full. a:b.zip was not changed.");
    }

    #[test]
    fn the_flp_entry_name_is_legal() {
        assert_eq!(flp_name_in_zip(Path::new("/out/a:b.flp")), "a_b.flp");
        assert_eq!(flp_name_in_zip(Path::new("/out/Song.zip")), "Song.flp");
    }
}
