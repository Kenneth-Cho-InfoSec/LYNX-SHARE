//! `DawProject.cpp`'s external-file lookup (`Imp::locateFile`, C++ lines 1552-1605): a FileReference's
//! path, the user's relocation, and the file's name next to the project, in that order.
//!
//! The embedded-file half (a ZIP entry, `saveEmbedded`) and the missing-files report stay at the
//! caller: this is the candidate list and the first one that exists.

use crate::dawproject_helpers::path_file_name;
use lynx_formats::dawproject::import_daw_project_into;
use lynx_formats::flp_import::FlpImportReport;
use lynx_formats::model::MemoryProject;
use lynx_formats::xml::{Document, Element};
use lynx_formats::zip;
use std::collections::{BTreeMap, BTreeSet};

/// The size cap the package readers use for one embedded file (512 MiB).
pub const MAX_EMBEDDED_BYTES: usize = 512 << 20;

/// One place to look for an external file, and whether finding it there counts as "relocated"
/// (only the file's bare name next to the project does, as the C++ reports it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileCandidate {
    pub path: String,
    pub relocated: bool,
}

impl FileCandidate {
    fn new(path: impl Into<String>, relocated: bool) -> Self {
        Self { path: path.into(), relocated }
    }
}

/// A located external file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedFile {
    pub path: String,
    /// Found under the project by its bare name and not at the path itself (`relocated && c != path`).
    pub relocated: bool,
}

/// What the lookup may use (`DawProjectImportOptions::common`'s file fields).
#[derive(Clone, Copy)]
pub struct LocateOptions<'a> {
    pub project_folder: &'a str,
    /// The user's saved relocation for this path (`relocations[path]`).
    pub relocation: Option<&'a str>,
    /// The filesystem check; `None` is the C++'s empty `std::function` (nothing is found).
    pub file_exists: Option<&'a dyn Fn(&str) -> bool>,
}

impl Default for LocateOptions<'_> {
    fn default() -> Self {
        Self { project_folder: "", relocation: None, file_exists: None }
    }
}

/// `locateFile`'s candidate list, in the order the C++ tries it: the relocation, the path itself, the
/// path under the project (when relative), then the bare file name under the project.
pub fn external_file_candidates(path: &str, project_folder: &str, relocation: Option<&str>) -> Vec<FileCandidate> {
    let mut candidates = Vec::new();
    if let Some(relocation) = relocation {
        candidates.push(FileCandidate::new(relocation, false));
    }
    candidates.push(FileCandidate::new(path, false));
    if !project_folder.is_empty() {
        let mut folder = project_folder.to_owned();
        if !folder.ends_with('/') && !folder.ends_with('\\') {
            folder.push('/');
        }
        // the C++ checks only a leading separator or a drive letter, not a separator after it
        let bytes = path.as_bytes();
        let absolute = path.starts_with('/')
            || path.starts_with('\\')
            || (bytes.len() > 1 && bytes[1] == b':');
        if !absolute {
            candidates.push(FileCandidate::new(format!("{folder}{path}"), false));
        }
        candidates.push(FileCandidate::new(format!("{folder}{}", path_file_name(path)), true));
    }
    candidates
}

/// `locateFile` for an external file: the first candidate that exists, else `None` (the caller lists
/// it as missing). A relocation is not reported as relocated, as in the C++.
pub fn locate_external_file(path: &str, options: &LocateOptions<'_>) -> Option<LocatedFile> {
    let Some(file_exists) = options.file_exists else {
        return None;
    };
    for candidate in external_file_candidates(path, options.project_folder, options.relocation) {
        if file_exists(&candidate.path) {
            return Some(LocatedFile {
                relocated: candidate.relocated && candidate.path != path,
                path: candidate.path,
            });
        }
    }
    None
}

/// One file a project references that does not exist on this PC (`MissingFiles.h` `MissingFile`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MissingFile {
    /// As the project saved it.
    pub path: String,
    /// "Kick", "Audio clip: Vocals": what uses it, once each.
    pub used_by: Vec<String>,
    /// The copy picked on this PC ("" = still missing).
    pub found: String,
    pub skipped: bool,
}

/// The import report's file fields (`FlpImportReport`): the counters and lists `resolveFile` fills.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileReport {
    pub missing_samples: i32,
    pub relocated_samples: i32,
    pub missing_files: Vec<MissingFile>,
    /// Saved path → the copy found elsewhere.
    pub relocated_files: Vec<(String, String)>,
    /// `notReproduced` notes from here ("Embedded audio (no place to save it)").
    pub not_reproduced: Vec<String>,
}

/// `pathKey`: lower-case, one separator, no trailing separator.
fn path_key(path: &str) -> String {
    let mut key: String = path
        .chars()
        .map(|c| if c == '\\' || c == '/' { '/' } else { c.to_ascii_lowercase() })
        .collect();
    while key.len() > 1 && key.ends_with('/') {
        key.pop();
    }
    key
}

/// `addMissingFile`: one entry per path (by key), each user once.
pub fn add_missing_file(list: &mut Vec<MissingFile>, path: &str, user: &str) {
    if path.is_empty() {
        return;
    }
    let key = path_key(path);
    let at = match list.iter().position(|m| path_key(&m.path) == key) {
        Some(at) => at,
        None => {
            list.push(MissingFile { path: path.to_owned(), ..Default::default() });
            list.len() - 1
        }
    };
    if !user.is_empty() && !list[at].used_by.iter().any(|u| u == user) {
        list[at].used_by.push(user.to_owned());
    }
}

/// `Imp::embedded`: one file from the project's ZIP, by its full entry name. `None` (and a
/// `notReproduced` note) when the entry is missing or cannot be read; an existing empty entry is
/// `Some([])`, as the C++ extract succeeds for it.
pub fn embedded_file(reader: &zip::Reader<'_>, path: &str, what: &str, report: &mut FileReport) -> Option<Vec<u8>> {
    match reader.extract_name(path, MAX_EMBEDDED_BYTES) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            report.not_reproduced.push(format!("{what} (file missing in the project: {path})"));
            None
        }
    }
}

/// What `resolveFile` may use (`DawProjectImportOptions::common` plus the ZIP and report).
pub struct ResolveOptions<'a> {
    pub project_folder: &'a str,
    pub relocations: &'a BTreeMap<String, String>,
    pub file_exists: Option<&'a dyn Fn(&str) -> bool>,
    /// Where an embedded file is saved: bytes and file name → path ("" when it cannot).
    pub save_embedded: Option<&'a mut dyn FnMut(&[u8], &str) -> String>,
    /// The project's ZIP, for an embedded file (`Imp::embedded`); `None` finds no embedded file.
    pub archive: Option<zip::Reader<'a>>,
}

/// `resolveFile` + `locateFile`: each path is looked for once (clips share files), the report keeps
/// the missing ones and the copies found elsewhere.
pub struct FileResolver<'a> {
    options: ResolveOptions<'a>,
    /// key (`"x|"` external / `"e|"` embedded + path) → the answer.
    resolved: BTreeMap<String, String>,
    missing_users: BTreeSet<(String, String)>,
    missing_seen: BTreeSet<String>,
    pub report: FileReport,
}

impl<'a> FileResolver<'a> {
    pub fn new(options: ResolveOptions<'a>) -> Self {
        Self {
            options,
            resolved: BTreeMap::new(),
            missing_users: BTreeSet::new(),
            missing_seen: BTreeSet::new(),
            report: FileReport::default(),
        }
    }

    /// The file a reference names on this computer; "" when it is not here. An embedded file is
    /// read from the project's ZIP ([`ResolveOptions::archive`]) and saved through
    /// [`ResolveOptions::save_embedded`].
    pub fn resolve(&mut self, path: &str, external: bool, user: &str) -> String {
        if path.is_empty() {
            return String::new();
        }
        let key = format!("{}{path}", if external { "x|" } else { "e|" });
        if let Some(found) = self.resolved.get(&key) {
            let found = found.clone();
            if found.is_empty()
                && self.missing_users.insert((path.to_owned(), user.to_owned()))
                && self.missing_seen.contains(path)
            {
                add_missing_file(&mut self.report.missing_files, path, user);
            }
            return found;
        }
        let found = self.locate(path, external, user);
        self.resolved.insert(key, found.clone());
        found
    }

    fn locate(&mut self, path: &str, external: bool, user: &str) -> String {
        if !external {
            let Some(archive) = self.options.archive.as_ref() else { return String::new() };
            let Some(bytes) = embedded_file(archive, path, "Embedded audio", &mut self.report) else {
                return String::new();
            };
            if bytes.is_empty() {
                return String::new();
            }
            if let Some(save) = self.options.save_embedded.as_mut() {
                return save(&bytes, &path_file_name(path));
            }
            self.report.not_reproduced.push("Embedded audio (no place to save it)".to_owned());
            return String::new();
        }
        let relocation = self.options.relocations.get(path).map(String::as_str);
        let candidates = external_file_candidates(path, self.options.project_folder, relocation);
        if let Some(file_exists) = self.options.file_exists {
            for candidate in candidates {
                if file_exists(&candidate.path) {
                    if candidate.relocated && candidate.path != path {
                        self.report.relocated_samples += 1;
                        self.report.relocated_files.push((path.to_owned(), candidate.path.clone()));
                    }
                    return candidate.path;
                }
            }
        }
        if self.missing_seen.insert(path.to_owned()) {
            self.report.missing_samples += 1;
        }
        self.missing_users.insert((path.to_owned(), user.to_owned()));
        add_missing_file(&mut self.report.missing_files, path, user);
        String::new()
    }
}

/// The file options of a whole DAWproject import (`DawProjectImportOptions::common`'s file fields).
pub struct ImportFileOptions<'a> {
    pub project_folder: &'a str,
    pub relocations: &'a BTreeMap<String, String>,
    pub file_exists: Option<&'a dyn Fn(&str) -> bool>,
    pub save_embedded: Option<&'a mut dyn FnMut(&[u8], &str) -> String>,
}

/// `path → external` for every `<File>` reference in project.xml (`flag (file, "external", false)`).
fn collect_file_refs(e: &Element<'_>, out: &mut BTreeMap<String, bool>) {
    for child in e.children("") {
        if child.name() == "File" {
            let path = child.attr("path");
            if !path.is_empty() {
                out.insert(path, child.attr("external") == "true");
            }
        }
        collect_file_refs(&child, out);
    }
}

/// The real DAWproject import (`lynx_formats::dawproject::import_daw_project_into`) with its
/// references resolved first: every sample's file goes through [`FileResolver`] (external: relocation,
/// project folder, name next to it; embedded: saved through `save_embedded`). The model still keeps one
/// sample per reference; an unresolved one has no path and no data, as the C++ leaves its channel
/// without a sample.
pub fn import_daw_project_with_files<'a>(
    bytes: &'a [u8],
    options: ImportFileOptions<'a>,
) -> Result<(MemoryProject, FlpImportReport, FileReport), String> {
    let mut project = MemoryProject::new();
    let mut report = import_daw_project_into(bytes, &mut project)?;
    let archive = zip::Reader::open(bytes).map_err(|e| format!("not a DAWproject file: {e}"))?;
    let mut external = BTreeMap::new();
    if let Ok(project_xml) = archive.extract_name("project.xml", MAX_EMBEDDED_BYTES) {
        if let Ok(text) = String::from_utf8(project_xml) {
            let mut doc = Document::default();
            if doc.parse(text).is_ok() {
                if let Some(root) = doc.root() {
                    collect_file_refs(&root, &mut external);
                }
            }
        }
    }
    let mut resolver = FileResolver::new(ResolveOptions {
        project_folder: options.project_folder,
        relocations: options.relocations,
        file_exists: options.file_exists,
        save_embedded: options.save_embedded,
        archive: Some(archive),
    });
    for sample in &mut project.samples {
        let Some(path) = sample.path.clone() else { continue };
        let is_external = external.get(&path).copied().unwrap_or(false);
        let found = resolver.resolve(&path, is_external, &format!("Audio clip: {}", sample.name));
        if found.is_empty() {
            sample.path = None;
            sample.data = None;
        } else {
            sample.path = Some(found);
        }
    }
    report.missing_samples += resolver.report.missing_samples;
    report.relocated_samples += resolver.report.relocated_samples;
    Ok((project, report, resolver.report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn exists(paths: &[&str]) -> impl Fn(&str) -> bool {
        let set: BTreeSet<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        move |path| set.contains(path)
    }

    /// A one-audio-clip DAWproject, as the C++ tests' minimal container.
    fn project_zip(path: &str, external: bool, embedded: Option<(&str, &[u8])>) -> Vec<u8> {
        let project = format!(
            r#"<Project version="1"><Structure><Track id="t" name="Guitar" contentType="audio"><Channel id="c" role="master"/></Track></Structure><Arrangement><Lanes><Lanes track="t"><Clips><Clip time="0" duration="1"><Audio channels="2" sampleRate="48000" duration="4"><File path="{path}" external="{external}"/></Audio></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#
        );
        let mut entries = vec![zip::NewEntry { name: "project.xml".into(), data: project.into_bytes() }];
        if let Some((name, data)) = embedded {
            entries.push(zip::NewEntry { name: name.into(), data: data.to_vec() });
        }
        zip::write(&entries).unwrap()
    }

    #[test]
    fn a_whole_import_resolves_its_sample_files() {
        // embedded: the entry is in the ZIP, saved through the callback
        let bytes = project_zip("audio/gtr.wav", false, Some(("audio/gtr.wav", b"RIFF")));
        let relocations = BTreeMap::new();
        let mut saved = None;
        {
            let mut save = |data: &[u8], name: &str| {
                saved = Some((data.to_vec(), name.to_owned()));
                "/saved/gtr.wav".to_owned()
            };
            let never = exists(&[]);
            let options = ImportFileOptions {
                project_folder: "/proj",
                relocations: &relocations,
                file_exists: Some(&never),
                save_embedded: Some(&mut save),
            };
            let (project, report, files) = import_daw_project_with_files(&bytes, options).unwrap();
            assert_eq!(project.samples.len(), 1);
            assert_eq!(project.samples[0].path.as_deref(), Some("/saved/gtr.wav"));
            assert_eq!(report.missing_samples, 0);
            assert!(files.not_reproduced.is_empty());
        }
        assert_eq!(saved, Some((b"RIFF".to_vec(), "gtr.wav".to_owned())));

        // external: found under the project folder
        let bytes = project_zip("takes/gtr.wav", true, None);
        let found = exists(&["/proj/takes/gtr.wav"]);
        let options = ImportFileOptions {
            project_folder: "/proj",
            relocations: &relocations,
            file_exists: Some(&found),
            save_embedded: None,
        };
        let (project, report, files) = import_daw_project_with_files(&bytes, options).unwrap();
        assert_eq!(project.samples[0].path.as_deref(), Some("/proj/takes/gtr.wav"));
        assert_eq!((report.missing_samples, report.relocated_samples), (0, 0));
        assert!(files.missing_files.is_empty());

        // missing: no path / data left, one missing entry
        let missing = exists(&[]);
        let options = ImportFileOptions {
            project_folder: "/proj",
            relocations: &relocations,
            file_exists: Some(&missing),
            save_embedded: None,
        };
        let (project, report, files) = import_daw_project_with_files(&bytes, options).unwrap();
        assert_eq!(project.samples[0].path, None);
        assert_eq!(project.samples[0].data, None);
        assert_eq!(report.missing_samples, 1);
        assert_eq!(files.missing_samples, 1);
        assert_eq!(files.missing_files[0].path, "takes/gtr.wav");
        assert_eq!(files.missing_files[0].used_by, ["Audio clip: gtr.wav"]);

        // the saved relocation finds it
        let mut relocations = BTreeMap::new();
        relocations.insert("takes/gtr.wav".to_owned(), "/elsewhere/gtr.wav".to_owned());
        let found = exists(&["/elsewhere/gtr.wav"]);
        let options = ImportFileOptions {
            project_folder: "/proj",
            relocations: &relocations,
            file_exists: Some(&found),
            save_embedded: None,
        };
        let (project, _, files) = import_daw_project_with_files(&bytes, options).unwrap();
        assert_eq!(project.samples[0].path.as_deref(), Some("/elsewhere/gtr.wav"));
        assert!(files.missing_files.is_empty());
    }

    // tests/DawProject190jfTests.inc: FileReference path="takes/gtr.wav", projectFolder "/proj",
    // fileExists on "/proj/takes/gtr.wav" - found next to the project, not counted as relocated
    #[test]
    fn a_relative_file_is_found_under_the_project() {
        let check = exists(&["/proj/takes/gtr.wav"]);
        let options = LocateOptions { project_folder: "/proj", relocation: None, file_exists: Some(&check) };
        assert_eq!(locate_external_file("takes/gtr.wav", &options), Some(LocatedFile { path: "/proj/takes/gtr.wav".into(), relocated: false }));
    }

    // ... and with no file there it is missing
    #[test]
    fn a_missing_file_is_not_located() {
        let check = exists(&[]);
        let options = LocateOptions { project_folder: "/proj", relocation: None, file_exists: Some(&check) };
        assert_eq!(locate_external_file("takes/gtr.wav", &options), None);
        // no fileExists callback: the C++ checks no candidate at all
        assert_eq!(locate_external_file("takes/gtr.wav", &LocateOptions { project_folder: "/proj", ..Default::default() }), None);
    }

    // ... and the saved relocation finds it (the C++ does not report this as relocated)
    #[test]
    fn the_saved_relocation_is_tried_first() {
        let check = exists(&["/elsewhere/gtr.wav", "takes/gtr.wav"]);
        let options = LocateOptions { project_folder: "/proj", relocation: Some("/elsewhere/gtr.wav"), file_exists: Some(&check) };
        assert_eq!(locate_external_file("takes/gtr.wav", &options), Some(LocatedFile { path: "/elsewhere/gtr.wav".into(), relocated: false }));
    }

    #[test]
    fn the_candidates_are_the_cpp_order() {
        let list = external_file_candidates("takes/gtr.wav", "/proj/", Some("/elsewhere/gtr.wav"));
        assert_eq!(
            list,
            [
                FileCandidate { path: "/elsewhere/gtr.wav".into(), relocated: false },
                FileCandidate { path: "takes/gtr.wav".into(), relocated: false },
                FileCandidate { path: "/proj/takes/gtr.wav".into(), relocated: false },
                FileCandidate { path: "/proj/gtr.wav".into(), relocated: true },
            ]
        );
        // an absolute path is not tried under the project, but its name is
        let list = external_file_candidates("C:\\samples\\kick.wav", "/proj", None);
        assert_eq!(
            list,
            [
                FileCandidate { path: "C:\\samples\\kick.wav".into(), relocated: false },
                FileCandidate { path: "/proj/kick.wav".into(), relocated: true },
            ]
        );
        // a drive-relative path ("C:x") is absolute for the C++ check too
        assert_eq!(external_file_candidates("C:x.wav", "/proj", None).len(), 2);
        // no project folder: only the path itself (and the relocation)
        assert_eq!(external_file_candidates("a.wav", "", None), [FileCandidate { path: "a.wav".into(), relocated: false }]);
    }

    #[test]
    fn a_file_found_by_its_name_is_reported_as_relocated() {
        let check = exists(&["/proj/kick.wav"]);
        let options = LocateOptions { project_folder: "/proj", relocation: None, file_exists: Some(&check) };
        assert_eq!(locate_external_file("C:\\samples\\kick.wav", &options), Some(LocatedFile { path: "/proj/kick.wav".into(), relocated: true }));
        // the path itself is never "relocated", even if a caller counts it
        let check = exists(&["C:\\samples\\kick.wav"]);
        let options = LocateOptions { project_folder: "/proj", relocation: None, file_exists: Some(&check) };
        assert_eq!(locate_external_file("C:\\samples\\kick.wav", &options), Some(LocatedFile { path: "C:\\samples\\kick.wav".into(), relocated: false }));
    }

    #[test]
    fn an_embedded_file_is_saved_under_its_name() {
        // DawProject190jfTests.inc: io.common.saveEmbedded = [&saved] (bytes, name)
        let relocations = BTreeMap::new();
        let entries = vec![zip::NewEntry { name: "takes/gtr.wav".into(), data: b"RIFF".to_vec() }];
        let bytes = zip::write(&entries).unwrap();
        let mut saved = None;
        {
            let archive = zip::Reader::open(&bytes).unwrap();
            let mut save = |bytes: &[u8], name: &str| {
                saved = Some((bytes.to_vec(), name.to_owned()));
                "/proj/saved/gtr.wav".to_owned()
            };
            let mut resolver = FileResolver::new(ResolveOptions {
                project_folder: "/proj",
                relocations: &relocations,
                file_exists: None,
                save_embedded: Some(&mut save),
                archive: Some(archive),
            });
            assert_eq!(resolver.resolve("takes/gtr.wav", false, "Audio clip: Guitar"), "/proj/saved/gtr.wav");
            // the same path is resolved once (the cache)
            assert_eq!(resolver.resolve("takes/gtr.wav", false, "Sampler: Guitar"), "/proj/saved/gtr.wav");
            assert_eq!(resolver.report.missing_samples, 0);
        }
        assert_eq!(saved, Some((b"RIFF".to_vec(), "gtr.wav".to_owned())));

        // no place to save it: a note, no path; a missing entry is noted too, once
        let mut resolver = FileResolver::new(ResolveOptions {
            project_folder: "/proj",
            relocations: &relocations,
            file_exists: None,
            save_embedded: None,
            archive: Some(zip::Reader::open(&bytes).unwrap()),
        });
        assert_eq!(resolver.resolve("takes/gtr.wav", false, "Audio clip: Guitar"), "");
        assert_eq!(resolver.resolve("takes/gtr.wav", false, "Audio clip: Guitar"), "");
        assert_eq!(resolver.report.not_reproduced, ["Embedded audio (no place to save it)"]);
        assert_eq!(resolver.resolve("other.wav", false, "Audio clip: Other"), "");
        assert_eq!(resolver.report.not_reproduced[1], "Embedded audio (file missing in the project: other.wav)");
        assert_eq!(resolver.report.not_reproduced.len(), 2);
    }

    #[test]
    fn a_missing_file_is_reported_once_with_every_user() {
        // resolveFile caches the empty answer by path; addMissingFile keeps one entry per path key
        let relocations = BTreeMap::new();
        let never = |_: &str| false;
        let mut resolver = FileResolver::new(ResolveOptions {
            project_folder: "/proj",
            relocations: &relocations,
            file_exists: Some(&never),
            save_embedded: None,
            archive: None,
        });
        assert_eq!(resolver.resolve("takes/gtr.wav", true, "Audio clip: Guitar"), "");
        assert_eq!(resolver.resolve("takes/gtr.wav", true, "Sampler: Drums"), "");
        assert_eq!(resolver.report.missing_samples, 1);
        assert_eq!(resolver.report.missing_files.len(), 1);
        assert_eq!(resolver.report.missing_files[0].path, "takes/gtr.wav");
        assert_eq!(resolver.report.missing_files[0].used_by, ["Audio clip: Guitar", "Sampler: Drums"]);
        // another spelling of the same path is the same entry
        assert_eq!(resolver.resolve("TAKES\\GTR.WAV", true, "Insert 1: Newtone"), "");
        assert_eq!(resolver.report.missing_files.len(), 1);
        assert_eq!(resolver.report.missing_samples, 2); // a different raw path is counted
    }

    #[test]
    fn a_relocated_file_is_reported_with_its_saved_path() {
        // DawProject190jfTests.inc: only "/proj/kick.wav" exists for "C:\\samples\\kick.wav"
        let relocations = BTreeMap::new();
        let check = exists(&["/proj/kick.wav"]);
        let mut resolver = FileResolver::new(ResolveOptions {
            project_folder: "/proj",
            relocations: &relocations,
            file_exists: Some(&check),
            save_embedded: None,
            archive: None,
        });
        assert_eq!(resolver.resolve("C:\\samples\\kick.wav", true, "Audio clip: Kick"), "/proj/kick.wav");
        assert_eq!(resolver.report.relocated_samples, 1);
        assert_eq!(resolver.report.relocated_files, [("C:\\samples\\kick.wav".to_owned(), "/proj/kick.wav".to_owned())]);
    }

    #[test]
    fn an_embedded_file_comes_from_the_projects_zip() {
        // DawProject190jfTests.inc: the container holds project.xml, metadata.xml and embedded audio
        let entries = vec![
            zip::NewEntry { name: "project.xml".into(), data: b"<Project/>".to_vec() },
            zip::NewEntry { name: "audio/gtr.wav".into(), data: vec![1, 2, 3] },
            zip::NewEntry { name: "audio/empty.wav".into(), data: vec![] },
        ];
        let bytes = zip::write(&entries).unwrap();
        let reader = zip::Reader::open(&bytes).unwrap();
        let mut report = FileReport::default();
        assert_eq!(embedded_file(&reader, "audio/gtr.wav", "Embedded audio", &mut report), Some(vec![1, 2, 3]));
        assert!(report.not_reproduced.is_empty());
        // an entry that exists but is empty is not missing
        assert_eq!(embedded_file(&reader, "audio/empty.wav", "Embedded audio", &mut report), Some(vec![]));
        assert!(report.not_reproduced.is_empty());
        // a missing entry is a note, not an error
        assert_eq!(embedded_file(&reader, "audio/nope.wav", "Embedded audio", &mut report), None);
        assert_eq!(report.not_reproduced, ["Embedded audio (file missing in the project: audio/nope.wav)"]);
        // another kind of embedded file names itself
        assert_eq!(embedded_file(&reader, "state.bin", "Plug-in state", &mut report), None);
        assert_eq!(report.not_reproduced[1], "Plug-in state (file missing in the project: state.bin)");
    }
}
