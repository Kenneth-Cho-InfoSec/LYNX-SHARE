//! Project packages and sample collection. Port of `src/engine/ProjectPackage.{h,cpp}`.
//!
//! A package is a .zip holding the project and every sample it uses side by side (FL's "zipped
//! loop package"), the project's sample paths rewritten to point there; opening one extracts it
//! into a folder of its own and opens the project inside. "Collect" copies a project's samples
//! into one folder.
//!
//! Boundary: the `Song` fields that name samples and the project's own JSON writer live in the
//! project model, so they are the `PackageProject` trait (`referenced_samples`,
//! `apply_relocations`) and a `project_bytes` closure. The archive is `lynx-formats`' ZIP
//! reader/writer.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use lynx_formats::zip::{self, NewEntry, Reader};

/// What a package or collection did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageResult {
    /// Samples written into the package / folder.
    pub files: usize,
    /// Samples the project references that are not on this PC (left out).
    pub missing: Vec<String>,
}

/// The project model the packaging needs: the sample paths it carries, and pointing them at copies.
pub trait PackageProject {
    fn referenced_samples(&self) -> Vec<String>;
    fn apply_relocations(&mut self, relink: &BTreeMap<String, String>);
}

/// `stem` when it is free, else `stem_2`, `stem_3`... (FL's rule for backup and collected names).
pub fn unique_name(stem: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(stem) {
        return stem.to_owned();
    }
    let mut n = 2;
    loop {
        let name = format!("{stem}_{n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// The file name part of a path written with either separator.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or("")
}

fn split_name(file: &str) -> (&str, &str) {
    match file.rfind('.') {
        Some(dot) if dot != 0 => (&file[..dot], &file[dot..]),
        _ => (file, ""),
    }
}

/// A path is absolute when it starts at a root: `/x`, `\\server`, or a drive letter `C:\x`.
pub fn is_absolute_path(path: &str) -> bool {
    Path::new(path).is_absolute()
        || path.starts_with("\\\\")
        || path.starts_with("//")
        || (path.len() >= 3 && path.as_bytes()[1] == b':' && path.as_bytes()[2].is_ascii_alphabetic() && matches!(path.as_bytes()[0], b'A'..=b'Z' | b'a'..=b'z'))
}

/// Original sample path -> its flat, unique name inside the package (`subfolder` prefixes it).
pub fn package_plan(paths: &[String], subfolder: &str) -> BTreeMap<String, String> {
    let mut plan = BTreeMap::new();
    let mut used: HashSet<String> = HashSet::new();
    for path in paths {
        let file = file_name(path);
        if file.is_empty() {
            continue;
        }
        let (stem, ext) = split_name(file);
        let name = unique_name(stem, |s| used.contains(&lower(&format!("{s}{ext}")))) + ext;
        used.insert(lower(&name));
        plan.insert(path.clone(), if subfolder.is_empty() { name } else { format!("{subfolder}/{name}") });
    }
    plan
}

fn source_of(path: &str) -> Option<PathBuf> {
    if is_absolute_path(path) {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn is_child_of(source: &Path, folder: &Path) -> bool {
    let (Ok(source), Ok(folder)) = (source.canonicalize(), folder.canonicalize()) else {
        return false;
    };
    source != folder && source.starts_with(&folder)
}

/// Writes `zip` (replaced only once complete) with the project and its samples beside it, flat.
/// `project_bytes` writes the packed project (its relocations applied).
pub fn export_zip<P: PackageProject + Clone>(
    project: &P,
    project_name: &str,
    zip: &Path,
    project_bytes: impl FnOnce(&P) -> Vec<u8>,
) -> Result<PackageResult, String> {
    let mut result = PackageResult::default();
    let plan = package_plan(&project.referenced_samples(), "");
    let mut packed = project.clone();
    let mut relink = BTreeMap::new();
    let mut entries = Vec::new();
    for (original, inside) in plan {
        let Some(source) = source_of(&original) else {
            result.missing.push(original);
            continue; // the project keeps the old path (the Missing files dialog can find it later)
        };
        let data = std::fs::read(&source).map_err(|e| format!("could not read {}: {e}", source.display()))?;
        entries.push(NewEntry { name: inside.clone(), data });
        relink.insert(original, inside);
        result.files += 1;
    }
    packed.apply_relocations(&relink);

    let name = legal_file_name(if project_name.is_empty() { "untitled" } else { project_name });
    entries.push(NewEntry { name: format!("{name}.lynx"), data: project_bytes(&packed) });
    let archive = zip::write(&entries)?;
    crate::safe_write::write_data(zip, &archive)?;
    Ok(result)
}

/// Copies the project's samples into `folder` (names made unique, existing files never
/// overwritten); `relink` receives original path -> copy.
pub fn collect_samples<P: PackageProject>(
    project: &P,
    folder: &Path,
    relink: &mut BTreeMap<String, String>,
) -> Result<PackageResult, String> {
    let mut result = PackageResult::default();
    relink.clear();
    std::fs::create_dir_all(folder).map_err(|_| format!("could not create {}", folder.display()))?;
    for original in project.referenced_samples() {
        let Some(source) = source_of(&original) else {
            result.missing.push(original);
            continue;
        };
        if source.parent() == Some(folder) {
            relink.insert(original, source.to_string_lossy().into_owned());
            continue;
        }
        let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "sample".into());
        let unique = unique_name(&stem, |s| folder.join(format!("{s}{ext}")).exists());
        let target = folder.join(format!("{unique}{ext}"));
        std::fs::copy(&source, &target).map_err(|_| format!("could not copy {}", source.display()))?;
        relink.insert(original, target.to_string_lossy().into_owned());
        result.files += 1;
    }
    Ok(result)
}

/// FL's Export > Project data files: every file the project uses copied flat into one folder
/// (unique names, nothing overwritten); the project keeps its paths and no project file is written.
pub fn copy_data_files<P: PackageProject>(project: &P, folder: &Path) -> Result<PackageResult, String> {
    let mut result = PackageResult::default();
    std::fs::create_dir_all(folder).map_err(|_| format!("could not create {}", folder.display()))?;
    for original in project.referenced_samples() {
        let Some(source) = source_of(&original) else {
            result.missing.push(original);
            continue;
        };
        let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "sample".into());
        let unique = unique_name(&stem, |s| folder.join(format!("{s}{ext}")).exists());
        std::fs::copy(&source, folder.join(format!("{unique}{ext}"))).map_err(|_| format!("could not copy {}", source.display()))?;
        result.files += 1;
    }
    Ok(result)
}

/// Live's Collect All and Save: files outside `project_folder` are copied into
/// `project_folder/Samples/Imported` (unique names); `relink` gets original path -> copy.
/// Files already inside the folder (recordings, earlier collected files) are left alone.
pub fn collect_into_project<P: PackageProject>(
    project: &P,
    project_folder: &Path,
    relink: &mut BTreeMap<String, String>,
) -> Result<PackageResult, String> {
    let mut result = PackageResult::default();
    relink.clear();
    let target = project_folder.join("Samples").join("Imported");
    for original in project.referenced_samples() {
        let Some(source) = source_of(&original) else {
            result.missing.push(original);
            continue;
        };
        if is_child_of(&source, project_folder) {
            continue;
        }
        std::fs::create_dir_all(&target).map_err(|_| format!("could not create {}", target.display()))?;
        let ext = source.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let stem = source.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "sample".into());
        let unique = unique_name(&stem, |s| target.join(format!("{s}{ext}")).exists());
        let copy = target.join(format!("{unique}{ext}"));
        std::fs::copy(&source, &copy).map_err(|_| format!("could not copy {}", source.display()))?;
        relink.insert(original, copy.to_string_lossy().into_owned());
        result.files += 1;
    }
    Ok(result)
}

/// A name a filesystem accepts (JUCE's `createLegalFileName`): no separators, reserved
/// characters or control characters, and no trailing dot or space.
pub fn legal_file_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_control() || "?*<>|\"/\\:".contains(c) { '_' } else { c })
        .collect();
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    if out.is_empty() {
        "untitled".to_owned()
    } else {
        out
    }
}

fn walk(dir: &Path, files: bool, predicate: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if !files && predicate(&path) {
                out.push(path.clone());
            }
            walk(&path, files, predicate, out);
        } else if files && predicate(&path) {
            out.push(path);
        }
    }
}

fn extension_is(path: &Path, ext: &str) -> bool {
    path.extension().map(|e| e.to_string_lossy().eq_ignore_ascii_case(ext)).unwrap_or(false)
}

fn nonexistent_child(root: &Path, stem: &str, suffix: &str) -> PathBuf {
    let stem = legal_file_name(stem);
    let first = root.join(format!("{stem}{suffix}"));
    if !first.exists() {
        return first;
    }
    let mut n = 2;
    loop {
        let candidate = root.join(format!("{stem}_{n}{suffix}"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// The project file inside a `.band` folder `file` is or lies in, if any.
pub fn garage_band_package(file: &Path) -> Option<PathBuf> {
    let mut current = Some(file);
    while let Some(f) = current {
        if f.is_dir()
            && extension_is(f, "band")
            && (f.join("projectData").is_file() || f.join("Alternatives/000/ProjectData").is_file())
        {
            return Some(f.to_path_buf());
        }
        current = f.parent();
    }
    None
}

/// The folder opened packages are extracted into: `<documents>/LYNX/Projects/Unpacked`.
pub fn default_extract_root(documents: &Path) -> PathBuf {
    documents.join("LYNX").join("Projects").join("Unpacked")
}

fn safe_entry_path(folder: &Path, name: &str) -> Option<PathBuf> {
    let normalised = name.replace('\\', "/");
    let mut out = folder.to_path_buf();
    for part in normalised.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return None; // never outside the folder
        }
        if part.contains(':') {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// Extracts a package into a new folder under `destination_root` (named after the zip, made
/// unique) and returns the project file inside (the first .lynx, then .flp, .flm, .blx; else a
/// GarageBand .band folder). `Err` for an invalid or project-less package.
pub fn extract_zip(zip_path: &Path, destination_root: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(zip_path).map_err(|e| format!("could not read {}: {e}", zip_path.display()))?;
    let reader = Reader::open(&bytes)?;
    if reader.entries().is_empty() {
        return Err("not a project package (empty or not a zip file)".into());
    }
    let zip_name = zip_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let has = |e: &lynx_formats::zip::EntryInfo, suffix: &str| e.name.to_lowercase().ends_with(&suffix.to_lowercase());
    let has_project = reader.entries().iter().any(|e| {
        has(e, ".lynx")
            || has(e, ".flp")
            || has(e, ".flm")
            || e.name.to_lowercase().contains(".band/projectdata")
            || e.name.to_lowercase().contains(".band/alternatives/000/projectdata")
            || (extension_is(zip_path, "band") && (e.name == "projectData" || e.name == "Alternatives/000/ProjectData"))
            || has(e, ".blx")
            || (extension_is(zip_path, "blx") && has(e, ".json"))
    });
    if !has_project {
        return Err("the package has no project file (.lynx, .flp or .flm)".into());
    }

    std::fs::create_dir_all(destination_root).map_err(|_| format!("could not create {}", destination_root.display()))?;
    let zipped_band = extension_is(zip_path, "band");
    let stem = Path::new(&zip_name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| zip_name.clone());
    let folder = nonexistent_child(destination_root, &stem, if zipped_band { ".band" } else { "" });
    std::fs::create_dir_all(&folder).map_err(|_| format!("could not create {}", folder.display()))?;

    for (i, entry) in reader.entries().iter().enumerate() {
        if entry.is_directory() {
            continue;
        }
        let Some(target) = safe_entry_path(&folder, &entry.name) else {
            return Err(format!("the package has an entry outside its folder: {}", entry.name));
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|_| format!("could not create {}", parent.display()))?;
        }
        let data = reader.extract(i, 1 << 31)?;
        crate::safe_write::write_data(&target, &data)?;
    }

    for ext in ["lynx", "flp", "flm", "blx"] {
        let mut found = Vec::new();
        walk(&folder, true, &|p| extension_is(p, ext), &mut found);
        found.sort();
        if let Some(first) = found.into_iter().next() {
            return Ok(first);
        }
    }
    if extension_is(zip_path, "blx") {
        let mut found = Vec::new();
        walk(&folder, true, &|p| extension_is(p, "json"), &mut found);
        found.sort();
        if let Some(first) = found.into_iter().next() {
            let blx = first.with_file_name(format!("{}.blx", legal_file_name(&stem)));
            if std::fs::copy(&first, &blx).is_ok() {
                return Ok(blx);
            }
        }
    }
    if zipped_band && garage_band_package(&folder).as_deref() == Some(folder.as_path()) {
        return Ok(folder);
    }
    let mut bands = Vec::new();
    walk(&folder, false, &|p| p.is_dir() && extension_is(p, "band"), &mut bands);
    bands.sort();
    for band in bands {
        if garage_band_package(&band).as_deref() == Some(band.as_path()) {
            return Ok(band);
        }
    }
    Err("the package has no project file (.lynx, .flp or .flm)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct FakeProject {
        samples: Vec<String>,
        relocated: BTreeMap<String, String>,
    }

    impl PackageProject for FakeProject {
        fn referenced_samples(&self) -> Vec<String> {
            self.samples.clone()
        }
        fn apply_relocations(&mut self, relink: &BTreeMap<String, String>) {
            self.relocated = relink.clone();
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-package-{name}-{}", crate::remote_files::random_token().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(dir: &Path, name: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, name.as_bytes()).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn unique_names_grow_and_keep_extensions() {
        assert_eq!(unique_name("kick", |_| false), "kick");
        let taken = ["kick", "kick_2"];
        assert_eq!(unique_name("kick", |s| taken.contains(&s)), "kick_3");
        let paths = vec!["/a/Kick.wav".to_string(), "/b/kick.wav".to_string(), "/c/Kick.wav".to_string()];
        let plan = package_plan(&paths, "");
        assert_eq!(plan["/a/Kick.wav"], "Kick.wav");
        assert_eq!(plan["/b/kick.wav"], "kick_2.wav"); // case-insensitive: one name per file
        assert_eq!(plan["/c/Kick.wav"], "Kick_3.wav");
    }

    #[test]
    fn export_zip_writes_the_project_and_samples() {
        let dir = scratch("export");
        let samples = [sample(&dir, "kick.wav"), sample(&dir, "snare.wav"), dir.join("gone.wav").to_string_lossy().into_owned()];
        let project = FakeProject { samples: samples.to_vec(), relocated: BTreeMap::new() };
        let zip = dir.join("Song.zip");
        let result = export_zip(&project, "My Song", &zip, |p| format!("{:?}", p.relocated).into_bytes()).unwrap();
        assert_eq!(result.files, 2);
        assert_eq!(result.missing, vec![samples[2].clone()]);

        let bytes = std::fs::read(&zip).unwrap();
        let reader = Reader::open(&bytes).unwrap();
        let names: Vec<&str> = reader.entries().iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"kick.wav") && names.contains(&"snare.wav") && names.contains(&"My Song.lynx"), "{names:?}");
        assert_eq!(reader.extract_name("kick.wav", 100).unwrap(), b"kick.wav");
        let project_json = String::from_utf8(reader.extract_name("My Song.lynx", 1000).unwrap()).unwrap();
        assert!(project_json.contains("kick.wav"), "{project_json}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_and_copy_are_unique_and_never_overwrite() {
        let dir = scratch("collect");
        let a = sample(&dir, "loop.wav");
        let sub = dir.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let b = sample(&sub, "loop.wav");
        let project = FakeProject { samples: vec![a.clone(), b.clone()], relocated: BTreeMap::new() };
        let folder = dir.join("collected");
        let mut relink = BTreeMap::new();
        let result = collect_samples(&project, &folder, &mut relink).unwrap();
        assert_eq!(result.files, 2);
        assert!(folder.join("loop.wav").is_file() && folder.join("loop_2.wav").is_file());
        assert_eq!(relink[&a], folder.join("loop.wav").to_string_lossy());
        // collecting again: a file already in the folder is re-pointed, not copied
        let inside = folder.join("loop.wav").to_string_lossy().into_owned();
        let project2 = FakeProject { samples: vec![inside.clone()], relocated: BTreeMap::new() };
        let mut again = BTreeMap::new();
        collect_samples(&project2, &folder, &mut again).unwrap();
        assert_eq!(again[&inside], inside);

        let flat = dir.join("flat");
        let copied = copy_data_files(&project, &flat).unwrap();
        assert_eq!(copied.files, 2);
        assert!(flat.join("loop.wav").is_file() && flat.join("loop_2.wav").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_into_project_leaves_files_already_inside() {
        let dir = scratch("into");
        let outside = sample(&dir, "outside.wav");
        let project_folder = dir.join("Project");
        std::fs::create_dir_all(&project_folder).unwrap();
        let inside = project_folder.join("recording.wav");
        std::fs::write(&inside, b"rec").unwrap();
        let project = FakeProject { samples: vec![outside.clone(), inside.to_string_lossy().into_owned()], relocated: BTreeMap::new() };
        let mut relink = BTreeMap::new();
        let result = collect_into_project(&project, &project_folder, &mut relink).unwrap();
        assert_eq!(result.files, 1);
        let target = project_folder.join("Samples/Imported/outside.wav");
        assert!(target.is_file());
        assert_eq!(relink[&outside], target.to_string_lossy());
        assert_eq!(relink.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_zip_round_trips_a_package() {
        let dir = scratch("extract");
        let samples = [sample(&dir, "kick.wav")];
        let project = FakeProject { samples: samples.to_vec(), relocated: BTreeMap::new() };
        let zip = dir.join("Pkg.zip");
        export_zip(&project, "Song", &zip, |_| b"{\"bpm\":120}".to_vec()).unwrap();
        let unpacked = dir.join("unpacked");
        let found = extract_zip(&zip, &unpacked).unwrap();
        assert_eq!(found.file_name().unwrap(), "Song.lynx");
        assert_eq!(std::fs::read(&found).unwrap(), b"{\"bpm\":120}");
        assert!(found.parent().unwrap().join("kick.wav").is_file());

        // a package with no project file is refused
        let entries = [NewEntry { name: "kick.wav".into(), data: b"x".to_vec() }];
        let no_project = dir.join("NoProject.zip");
        std::fs::write(&no_project, lynx_formats::zip::write(&entries).unwrap()).unwrap();
        assert!(extract_zip(&no_project, &unpacked).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_refuses_entries_outside_the_folder() {
        let dir = scratch("escape");
        let entries = [
            NewEntry { name: "Song.lynx".into(), data: b"{}".to_vec() },
            NewEntry { name: "../escape.txt".into(), data: b"bad".to_vec() },
        ];
        let zip = dir.join("Evil.zip");
        std::fs::write(&zip, lynx_formats::zip::write(&entries).unwrap()).unwrap();
        let unpacked = dir.join("unpacked");
        assert!(extract_zip(&zip, &unpacked).is_err());
        assert!(!dir.join("escape.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn garage_band_folders_and_default_root() {
        let dir = scratch("band");
        let band = dir.join("Song.band");
        std::fs::create_dir_all(band.join("Alternatives/000")).unwrap();
        std::fs::write(band.join("Alternatives/000/ProjectData"), b"proj").unwrap();
        assert_eq!(garage_band_package(&band.join("Alternatives/000/ProjectData")).as_deref(), Some(band.as_path()));
        assert_eq!(garage_band_package(&dir), None);
        assert_eq!(default_extract_root(Path::new("/home/u/Documents")), PathBuf::from("/home/u/Documents/LYNX/Projects/Unpacked"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
