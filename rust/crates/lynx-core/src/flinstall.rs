//! Settings › Files › FL Studio folder (round 190rh, issue #291): whether a folder is an FL Studio
//! installation, told from the files alone, read only. Port of `core/FlInstall.{h,cpp}` (paths are
//! UTF-8 strings; the Rust side uses the platform path).

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,          // an installation LYNX can read
    Missing,     // no such folder (the drive is not mounted, the folder was moved)
    NotReadable, // there, but this user may not read it
    UserData,    // FL's user data folder: the installation is another folder
    Several,     // a folder with more than one installation: `candidates`
    NotFl,       // something else
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    pub status: Option<Status>,
    pub folder: String,                  // the installation ("" unless ok)
    pub version: String,                 // "26.1.7.5654" from FL64.exe's version resource, "" when it can't be read
    pub missing: String,                 // ok, but a part is not there or not readable ("Data", "Plugins")
    pub candidates: Vec<String>,         // the installations found under `several`
}

impl Check {
    fn with(status: Status) -> Self {
        Self { status: Some(status), ..Default::default() }
    }

    pub fn status(&self) -> Status {
        self.status.unwrap_or(Status::NotFl)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    None,
    Folder,
    File,
    Denied,
}

fn text_of(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

fn lower(s: &str) -> String {
    s.chars().map(|c| c.to_ascii_lowercase()).collect()
}

fn kind_of(p: &Path) -> Kind {
    match fs::metadata(p) {
        Ok(m) if m.is_dir() => Kind::Folder,
        Ok(_) => Kind::File,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Kind::Denied,
        Err(_) => Kind::None,
    }
}

// The entries of a folder (None: it can't be listed).
fn list(folder: &Path) -> Option<Vec<PathBuf>> {
    let dir = fs::read_dir(folder).ok()?;
    let mut out = Vec::new();
    for entry in dir {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => break,
        };
        out.push(entry.path());
        if out.len() >= 20000 {
            break;
        }
    }
    out.sort();
    Some(out)
}

// `name` in the folder, ignoring case (empty = not there).
fn child(folder: &Path, name: &str) -> PathBuf {
    let direct = folder.join(name);
    if kind_of(&direct) != Kind::None {
        return direct;
    }
    if let Some(entries) = list(folder) {
        for e in entries {
            if let Some(file_name) = e.file_name() {
                if lower(&file_name.to_string_lossy()) == lower(name) {
                    return e;
                }
            }
        }
    }
    PathBuf::new()
}

fn has_folder(folder: &Path, name: &str) -> bool {
    let c = child(folder, name);
    !c.as_os_str().is_empty() && kind_of(&c) == Kind::Folder
}

// An installation: FL's program or engine next to its Data or Plugins folder; a copy of the two
// folders alone is enough.
fn is_install(f: &Path) -> bool {
    let data = has_folder(f, "Data");
    let plugins = has_folder(f, "Plugins");
    if data && plugins && has_folder(&child(f, "Plugins"), "Fruity") {
        return true;
    }
    for program in ["FL64.exe", "FL.exe", "FLEngine_x64.dll"] {
        let c = child(f, program);
        if !c.as_os_str().is_empty() && kind_of(&c) == Kind::File {
            return data || plugins;
        }
    }
    false
}

// FL's user data folder: Presets / Settings / Projects, no program.
fn is_user_data(f: &Path) -> bool {
    has_folder(f, "Presets") && (has_folder(f, "Settings") || has_folder(f, "Projects")) && !has_folder(f, "Plugins")
}

fn read(p: &Path, limit: u64) -> Vec<u8> {
    match fs::metadata(p) {
        Ok(m) if m.len() <= limit => fs::read(p).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn accept(f: &Path) -> Check {
    let mut c = Check { status: Some(Status::Ok), folder: text_of(f), ..Default::default() };
    for part in ["Data", "Plugins"] {
        let p = child(f, part);
        if p.as_os_str().is_empty() || list(&p).is_none() {
            c.missing = part.to_string();
            break;
        }
    }
    let exe = child(f, "FL64.exe");
    if !exe.as_os_str().is_empty() {
        c.version = version_of(&read(&exe, 64 << 20));
    }
    c
}

// The version in a Windows program's version resource (VS_FIXEDFILEINFO) as "a.b.c.d"; "" = none.
pub fn version_of(b: &[u8]) -> String {
    let mut i = 0;
    while i + 24 <= b.len() {
        if b[i] == 0xBD && b[i + 1] == 0x04 && b[i + 2] == 0xEF && b[i + 3] == 0xFE && b[i + 4] == 0 && b[i + 6] == 1 {
            let word = |at: usize| (b[at] as u32) | ((b[at + 1] as u32) << 8);
            return format!("{}.{}.{}.{}", word(i + 10), word(i + 8), word(i + 14), word(i + 12));
        }
        i += 1;
    }
    String::new()
}

// Never throws, never writes; follows the names ignoring case where the file system does not.
pub fn check(folder: &str) -> Check {
    let mut c = Check::with(Status::Missing);
    let text = folder.trim_end_matches(['/', '\\']);
    if text.is_empty() {
        return c;
    }
    let mut f = PathBuf::from(text);
    match kind_of(&f) {
        Kind::None => return c,
        Kind::Denied => {
            c.status = Some(Status::NotReadable);
            return c;
        }
        Kind::File => {
            f = f.parent().unwrap_or(Path::new("")).to_path_buf(); // (FL64.exe picked)
        }
        Kind::Folder => {}
    }
    let inside = list(&f);
    if inside.is_none()
        || inside.as_ref().map(|v| !v.is_empty() && v.iter().all(|e| kind_of(e) == Kind::Denied)).unwrap_or(false)
    {
        c.status = Some(Status::NotReadable); // (no permission to list it, or to look at anything in it)
        return c;
    }
    // itself; macOS' application; one or two levels up ("Data", "Plugins\Fruity" picked)
    let mut up = f.clone();
    for _ in 0..3 {
        if up.as_os_str().is_empty() {
            break;
        }
        if is_install(&up) {
            return accept(&up);
        }
        let app = child(&up, "Contents");
        if !app.as_os_str().is_empty() {
            let inside = app.join("Resources").join("FL");
            if is_install(&inside) {
                return accept(&inside);
            }
        }
        let parent = up.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        if parent == up {
            break;
        }
        up = parent;
    }
    if is_user_data(&f) {
        c.status = Some(Status::UserData);
        return c;
    }
    // below: "Image-Line", "Program Files" or the drive itself
    let mut below = f.clone();
    for next in ["Program Files", "Image-Line"] {
        let n = child(&below, next);
        if !n.as_os_str().is_empty() && kind_of(&n) == Kind::Folder {
            below = n;
        }
    }
    if let Some(entries) = list(&below) {
        for e in entries {
            if kind_of(&e) == Kind::Folder
                && e
                    .file_name()
                    .map(|n| lower(&n.to_string_lossy()).starts_with("fl studio"))
                    .unwrap_or(false)
                && is_install(&e)
            {
                c.candidates.push(text_of(&e));
            }
        }
    }
    if c.candidates.len() == 1 {
        return accept(Path::new(&c.candidates[0]));
    }
    c.status = Some(if c.candidates.is_empty() { Status::NotFl } else { Status::Several });
    c
}

// Where a Windows drive may be mounted on this system: the installations found there. Only looks
// at "<mount>/Program Files[ (x86)]/Image-Line".
pub fn on_mounted_drives(given: &[String]) -> Vec<String> {
    let roots: Vec<String> = if given.is_empty() {
        if cfg!(target_os = "linux") {
            vec!["/mnt".to_string(), "/media".to_string(), "/run/media".to_string()]
        } else {
            Vec::new()
        }
    } else {
        given.to_vec()
    };
    let mut out: Vec<String> = Vec::new();
    let mut look = |mount: &Path, out: &mut Vec<String>| {
        for programs in ["Program Files", "Program Files (x86)"] {
            let p = child(mount, programs);
            let maker = if p.as_os_str().is_empty() { PathBuf::new() } else { child(&p, "Image-Line") };
            if maker.as_os_str().is_empty() {
                continue;
            }
            if let Some(entries) = list(&maker) {
                for e in entries {
                    let name = e.file_name().map(|n| lower(&n.to_string_lossy())).unwrap_or_default();
                    let text = text_of(&e);
                    if name.starts_with("fl studio") && kind_of(&e) == Kind::Folder && is_install(&e) && !out.contains(&text) {
                        out.push(text);
                    }
                }
            }
        }
    };
    for r in roots {
        let root = PathBuf::from(&r);
        if let Some(mounts) = list(&root) {
            for m in mounts {
                if kind_of(&m) != Kind::Folder {
                    continue;
                }
                look(&m, &mut out);
                if root.file_name().map(|n| n == "media").unwrap_or(false) {
                    // (/media/<user>/<drive>, /run/media/<user>/<drive>)
                    if let Some(inner) = list(&m) {
                        for d in inner {
                            if kind_of(&d) == Kind::Folder {
                                look(&d, &mut out);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tag() -> String {
        format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())
    }

    fn is(p: &Path, install: &Path) -> bool {
        let c = check(&p.to_string_lossy());
        c.status() == Status::Ok && fs::canonicalize(&c.folder).ok() == fs::canonicalize(install).ok()
    }

    // noflnatives190rh_fl_folder
    #[test]
    fn fl_folder() {
        let root = std::env::temp_dir().join(format!("lynx-flfolder-{}", tag()));
        fs::create_dir_all(&root).unwrap();
        let maker = root.join("windows").join("program files").join("IMAGE-LINE"); // (a mount that shows other capitals)
        let fl25 = maker.join("FL Studio 2025");
        let fl26 = maker.join("FL Studio 2026");
        fs::create_dir_all(fl25.join("data")).unwrap();
        fs::create_dir_all(fl25.join("PLUGINS").join("fruity")).unwrap();
        std::fs::File::create(fl25.join("data").join("x.txt")).unwrap().write_all(b"x").unwrap();
        // the folder, its program, one inside, "Image-Line", the drive; a trailing slash
        assert!(is(&fl25, &fl25) && is(&fl25.join("data"), &fl25) && is(&fl25.join("PLUGINS").join("fruity"), &fl25) && is(&maker, &fl25) && is(&root.join("windows"), &fl25));
        assert_eq!(check(&(fl25.to_string_lossy().to_string() + "/")).status(), Status::Ok);
        std::fs::File::create(fl25.join("FL64.exe")).unwrap().write_all(b"not a program").unwrap();
        assert!(is(&fl25.join("FL64.exe"), &fl25) && check(&fl25.to_string_lossy()).version.is_empty());
        // two installations: the user chooses
        fs::create_dir_all(fl26.join("Data")).unwrap();
        fs::create_dir_all(fl26.join("Plugins").join("Fruity")).unwrap();
        let two = check(&maker.to_string_lossy());
        assert!(two.status() == Status::Several && two.candidates.len() == 2 && two.folder.is_empty());
        assert!(is(&fl26, &fl26));
        // found on mounted drives (/media/<user>/<drive> too), nothing outside Program Files
        let media = root.join("media").join("me");
        let drive = media.join("Drive").join("Program Files").join("Image-Line").join("FL Studio 21");
        fs::create_dir_all(drive.join("Data")).unwrap();
        fs::create_dir_all(drive.join("Plugins").join("Fruity")).unwrap();
        assert_eq!(on_mounted_drives(&[root.to_string_lossy().to_string()]).len(), 2);
        assert_eq!(on_mounted_drives(&[root.join("media").to_string_lossy().to_string()]).len(), 1);
        assert!(on_mounted_drives(&[root.join("nothing").to_string_lossy().to_string()]).is_empty());
        // not an installation
        fs::create_dir_all(root.join("Documents").join("Presets")).unwrap();
        fs::create_dir_all(root.join("Documents").join("Settings")).unwrap();
        assert_eq!(check(&root.join("Documents").to_string_lossy()).status(), Status::UserData);
        assert_eq!(check(&root.join("media").join("me").to_string_lossy()).status(), Status::NotFl);
        assert_eq!(check(&root.join("gone").to_string_lossy()).status(), Status::Missing);
        assert_eq!(check("").status(), Status::Missing);
        // the program's version, as Windows' resource holds it
        let mut exe = vec![0u8; 64];
        let info: [u8; 16] = [0xBD, 0x04, 0xEF, 0xFE, 0, 0, 1, 0, 1, 0, 26, 0, 0x16, 0x16, 7, 0];
        exe[16..32].copy_from_slice(&info);
        assert_eq!(version_of(&exe), "26.1.7.5654");
        assert!(version_of(&[]).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
