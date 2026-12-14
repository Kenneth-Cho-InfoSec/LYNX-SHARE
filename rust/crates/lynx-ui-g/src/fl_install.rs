//! Settings › Files › FL Studio folder (round 190rh, issue #291): whether a folder is an FL Studio installation, told
//! from the files alone (a Windows drive mounted on Linux has no registry), read only. The user may pick the folder
//! itself, one above it ("Image-Line", "Program Files"), one inside it ("Data") or macOS' application; `folder` is the
//! installation's.
//!
//! Port of `src/core/FlInstall.cpp` / `.h`. The file system is [`FileHost`]; [`RealFiles`] is the real one.

use std::path::{Path, PathBuf};

/// The largest number of entries a folder listing keeps (as in the C++).
const LIST_LIMIT: usize = 20000;
/// FL64.exe is read for its version resource only when it is at most this big.
const EXE_LIMIT: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// An installation LYNX can read.
    Ok,
    /// No such folder (the drive is not mounted, the folder was moved).
    Missing,
    /// There, but this user may not read it (a mount with another owner, no permissions).
    NotReadable,
    /// FL's user data folder (Documents\Image-Line\FL Studio): the installation is another folder.
    UserData,
    /// A folder with more than one installation: `candidates`.
    Several,
    /// Something else.
    NotFl,
}

impl Default for Status {
    fn default() -> Self {
        Status::NotFl
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    pub status: Status,
    /// The installation ("" unless ok).
    pub folder: String,
    /// "26.1.7.5654" from FL64.exe's version resource, "" when it can't be read.
    pub version: String,
    /// Ok, but a part is not there or not readable ("Data", "Plugins").
    pub missing: String,
    /// The installations found under [`Status::Several`].
    pub candidates: Vec<String>,
}

/// What a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    None,
    Folder,
    File,
    Denied,
}

/// The file system calls the check needs. Never writes.
pub trait FileHost {
    fn kind(&self, path: &Path) -> Kind;
    /// The entries of a folder; `None` when it can't be listed.
    fn list(&self, folder: &Path) -> Option<Vec<PathBuf>>;
    /// At most `limit` bytes of a file; empty when it is bigger or can't be read.
    fn read(&self, path: &Path, limit: u64) -> Vec<u8>;
}

/// The real file system.
pub struct RealFiles;

impl FileHost for RealFiles {
    fn kind(&self, path: &Path) -> Kind {
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => Kind::Folder,
            Ok(_) => Kind::File,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Kind::Denied,
            Err(_) => Kind::None,
        }
    }

    fn list(&self, folder: &Path) -> Option<Vec<PathBuf>> {
        let entries = std::fs::read_dir(folder).ok()?;
        let mut out = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => out.push(entry.path()),
                Err(_) => break,
            }
        }
        Some(out)
    }

    fn read(&self, path: &Path, limit: u64) -> Vec<u8> {
        let Ok(meta) = std::fs::metadata(path) else {
            return Vec::new();
        };
        if meta.len() > limit {
            return Vec::new();
        }
        std::fs::read(path).unwrap_or_default()
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name_text(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn lower(s: &str) -> String {
    // The C++ lowers bytes: only ASCII changes case.
    s.to_ascii_lowercase()
}

fn is_empty_path(p: &Path) -> bool {
    p.as_os_str().is_empty()
}

// The entries of a folder (None: it can't be listed), sorted as in the C++.
fn list(host: &dyn FileHost, folder: &Path) -> Option<Vec<PathBuf>> {
    let mut out = host.list(folder)?;
    out.truncate(LIST_LIMIT);
    out.sort();
    Some(out)
}

// `name` in the folder, ignoring case (empty = not there).
fn child(host: &dyn FileHost, folder: &Path, name: &str) -> PathBuf {
    let exact = folder.join(name);
    if host.kind(&exact) != Kind::None {
        return exact;
    }
    if let Some(entries) = list(host, folder) {
        for entry in entries {
            if lower(&name_text(&entry)) == lower(name) {
                return entry;
            }
        }
    }
    PathBuf::new()
}

fn has_folder(host: &dyn FileHost, folder: &Path, name: &str) -> bool {
    let c = child(host, folder, name);
    !is_empty_path(&c) && host.kind(&c) == Kind::Folder
}

// An installation: FL's program or engine next to its Data or Plugins folder; a copy of the two folders alone is enough.
fn is_install(host: &dyn FileHost, f: &Path) -> bool {
    let data = has_folder(host, f, "Data");
    let plugins = has_folder(host, f, "Plugins");
    if data && plugins && has_folder(host, &child(host, f, "Plugins"), "Fruity") {
        return true;
    }
    for program in ["FL64.exe", "FL.exe", "FLEngine_x64.dll"] {
        let c = child(host, f, program);
        if !is_empty_path(&c) && host.kind(&c) == Kind::File {
            return data || plugins;
        }
    }
    false
}

// FL's user data folder: Presets / Settings / Projects, no program.
fn is_user_data(host: &dyn FileHost, f: &Path) -> bool {
    has_folder(host, f, "Presets")
        && (has_folder(host, f, "Settings") || has_folder(host, f, "Projects"))
        && !has_folder(host, f, "Plugins")
}

fn accept(host: &dyn FileHost, f: &Path) -> Check {
    let mut c = Check { status: Status::Ok, folder: text(f), ..Check::default() };
    for part in ["Data", "Plugins"] {
        let p = child(host, f, part);
        if is_empty_path(&p) || list(host, &p).is_none() {
            c.missing = part.to_owned();
            break;
        }
    }
    let exe = child(host, f, "FL64.exe");
    if !is_empty_path(&exe) {
        c.version = version_of(&host.read(&exe, EXE_LIMIT));
    }
    c
}

/// The version in a Windows program's version resource (VS_FIXEDFILEINFO) as "a.b.c.d"; "" = none.
pub fn version_of(bytes: &[u8]) -> String {
    for i in 0..bytes.len().saturating_sub(23) {
        // signature, struct version 1.0
        if bytes[i] == 0xBD && bytes[i + 1] == 0x04 && bytes[i + 2] == 0xEF && bytes[i + 3] == 0xFE && bytes[i + 4] == 0 && bytes[i + 6] == 1 {
            let word = |at: usize| i32::from(bytes[at]) | i32::from(bytes[at + 1]) << 8;
            return format!("{}.{}.{}.{}", word(i + 10), word(i + 8), word(i + 14), word(i + 12));
        }
    }
    String::new()
}

/// What `folder` is, on the real file system.
pub fn check(folder: &str) -> Check {
    check_with(&RealFiles, folder)
}

/// What `folder` is. Never throws, never writes; follows the names ignoring case where the file system does not.
pub fn check_with(host: &dyn FileHost, folder: &str) -> Check {
    let mut c = Check { status: Status::Missing, ..Check::default() };
    let mut picked = folder.to_owned();
    while picked.len() > 1 && (picked.ends_with('/') || picked.ends_with('\\')) {
        picked.pop();
    }
    if picked.is_empty() {
        return c;
    }
    let mut f = PathBuf::from(&picked);
    match host.kind(&f) {
        Kind::None => return c,
        Kind::Denied => {
            c.status = Status::NotReadable;
            return c;
        }
        Kind::File => f = f.parent().map(Path::to_path_buf).unwrap_or_default(), // (FL64.exe picked)
        Kind::Folder => {}
    }
    let inside = list(host, &f);
    let nothing_readable = matches!(&inside, Some(entries) if !entries.is_empty() && entries.iter().all(|e| host.kind(e) == Kind::Denied));
    if inside.is_none() || nothing_readable {
        // (no permission to list it, or to look at anything in it)
        c.status = Status::NotReadable;
        return c;
    }
    // itself; macOS' application; one or two levels up ("Data", "Plugins\Fruity" picked)
    let mut up = f.clone();
    for _ in 0..3 {
        if is_empty_path(&up) {
            break;
        }
        if is_install(host, &up) {
            return accept(host, &up);
        }
        let app = child(host, &up, "Contents");
        if !is_empty_path(&app) {
            let inside = app.join("Resources").join("FL");
            if is_install(host, &inside) {
                return accept(host, &inside);
            }
        }
        match up.parent() {
            Some(parent) if parent != up => up = parent.to_path_buf(),
            _ => break,
        }
    }
    if is_user_data(host, &f) {
        c.status = Status::UserData;
        return c;
    }
    // below: "Image-Line", "Program Files" or the drive itself
    let mut below = f.clone();
    for next in ["Program Files", "Image-Line"] {
        let n = child(host, &below, next);
        if !is_empty_path(&n) && host.kind(&n) == Kind::Folder {
            below = n;
        }
    }
    if let Some(entries) = list(host, &below) {
        for e in entries {
            if host.kind(&e) == Kind::Folder && lower(&name_text(&e)).starts_with("fl studio") && is_install(host, &e) {
                c.candidates.push(text(&e));
            }
        }
    }
    if c.candidates.len() == 1 {
        return accept(host, Path::new(&c.candidates[0]));
    }
    c.status = if c.candidates.is_empty() { Status::NotFl } else { Status::Several };
    c
}

/// Where a Windows drive may be mounted on this system: the installations found there. Only looks at
/// `<mount>/Program Files[ (x86)]/Image-Line`.
pub fn on_mounted_drives(roots: &[String]) -> Vec<String> {
    on_mounted_drives_with(&RealFiles, roots)
}

pub fn on_mounted_drives_with(host: &dyn FileHost, given: &[String]) -> Vec<String> {
    let roots: Vec<String> = if !given.is_empty() {
        given.to_vec()
    } else {
        #[cfg(target_os = "linux")]
        {
            // Linux: the folders of /mnt, /media, /run/media
            vec!["/mnt".to_owned(), "/media".to_owned(), "/run/media".to_owned()]
        }
        #[cfg(not(target_os = "linux"))]
        {
            Vec::new()
        }
    };
    let mut out: Vec<String> = Vec::new();
    fn look(host: &dyn FileHost, out: &mut Vec<String>, mount: &Path) {
        for programs in ["Program Files", "Program Files (x86)"] {
            let p = child(host, mount, programs);
            let maker = if is_empty_path(&p) { PathBuf::new() } else { child(host, &p, "Image-Line") };
            if is_empty_path(&maker) {
                continue;
            }
            if let Some(entries) = list(host, &maker) {
                for e in entries {
                    if lower(&name_text(&e)).starts_with("fl studio")
                        && host.kind(&e) == Kind::Folder
                        && is_install(host, &e)
                        && !out.contains(&text(&e))
                    {
                        out.push(text(&e));
                    }
                }
            }
        }
    }
    for r in roots {
        let root = PathBuf::from(&r);
        if let Some(mounts) = list(host, &root) {
            for m in mounts {
                if host.kind(&m) != Kind::Folder {
                    continue;
                }
                look(host, &mut out, &m);
                // (/media/<user>/<drive>, /run/media/<user>/<drive>)
                if root.file_name().map(|n| n == "media").unwrap_or(false) {
                    if let Some(inner) = list(host, &m) {
                        for d in inner {
                            if host.kind(&d) == Kind::Folder {
                                look(host, &mut out, &d);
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
    use std::collections::HashMap;

    enum Node {
        Dir(Vec<PathBuf>),
        File(Vec<u8>),
        Denied,
    }

    #[derive(Default)]
    struct Fake {
        nodes: HashMap<PathBuf, Node>,
    }

    impl Fake {
        fn dir(&mut self, path: &str) {
            self.ensure_dir(Path::new(path));
        }

        fn ensure_dir(&mut self, path: &Path) {
            if self.nodes.contains_key(path) {
                return;
            }
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    self.ensure_dir(parent);
                }
            }
            self.nodes.insert(path.to_path_buf(), Node::Dir(Vec::new()));
            if let Some(parent) = path.parent() {
                if let Some(Node::Dir(children)) = self.nodes.get_mut(parent) {
                    children.push(path.to_path_buf());
                }
            }
        }

        fn file(&mut self, path: &str, bytes: &[u8]) {
            let p = PathBuf::from(path);
            self.ensure_dir(p.parent().unwrap());
            self.nodes.insert(p.clone(), Node::File(bytes.to_vec()));
            if let Some(Node::Dir(children)) = self.nodes.get_mut(p.parent().unwrap()) {
                children.push(p);
            }
        }

        fn deny(&mut self, path: &str) {
            let p = PathBuf::from(path);
            self.ensure_dir(p.parent().unwrap());
            self.nodes.insert(p.clone(), Node::Denied);
            if let Some(Node::Dir(children)) = self.nodes.get_mut(p.parent().unwrap()) {
                children.push(p);
            }
        }
    }

    impl FileHost for Fake {
        fn kind(&self, path: &Path) -> Kind {
            // An ancestor nobody may enter hides what is below it, as on a real file system.
            for ancestor in path.ancestors().skip(1) {
                if matches!(self.nodes.get(ancestor), Some(Node::Denied)) {
                    return Kind::Denied;
                }
            }
            match self.nodes.get(path) {
                Some(Node::Dir(_)) => Kind::Folder,
                Some(Node::File(_)) => Kind::File,
                Some(Node::Denied) => Kind::Denied,
                None => Kind::None,
            }
        }

        fn list(&self, folder: &Path) -> Option<Vec<PathBuf>> {
            match self.nodes.get(folder) {
                Some(Node::Dir(children)) => Some(children.clone()),
                _ => None,
            }
        }

        fn read(&self, path: &Path, limit: u64) -> Vec<u8> {
            match self.nodes.get(path) {
                Some(Node::File(bytes)) if bytes.len() as u64 <= limit => bytes.clone(),
                _ => Vec::new(),
            }
        }
    }

    const ROOT: &str = "/root";
    const MAKER: &str = "/root/windows/program files/IMAGE-LINE";

    fn tree() -> Fake {
        let mut fs = Fake::default();
        fs.dir("/root/windows/program files/IMAGE-LINE/FL Studio 2025/data");
        fs.dir("/root/windows/program files/IMAGE-LINE/FL Studio 2025/PLUGINS/fruity");
        fs.file("/root/windows/program files/IMAGE-LINE/FL Studio 2025/data/x.txt", b"x");
        fs
    }

    fn is(fs: &Fake, path: &str, install: &str) -> bool {
        let c = check_with(fs, path);
        c.status == Status::Ok && c.folder == install
    }

    // tests/Noflnatives190rhTests.inc: noflnatives190rh_fl_folder
    #[test]
    fn fl_folder_finds_an_installation_from_any_picked_folder() {
        let fs = tree();
        let fl25 = format!("{MAKER}/FL Studio 2025");
        // the folder, its program, one inside, "Image-Line", the drive; a trailing slash
        assert!(is(&fs, &fl25, &fl25));
        assert!(is(&fs, &format!("{fl25}/data"), &fl25));
        assert!(is(&fs, &format!("{fl25}/PLUGINS/fruity"), &fl25));
        assert!(is(&fs, MAKER, &fl25));
        assert!(is(&fs, "/root/windows", &fl25));
        assert_eq!(check_with(&fs, &format!("{fl25}/")).status, Status::Ok);

        // its program picked: the folder is the parent
        let mut fs = fs;
        fs.file(&format!("{fl25}/FL64.exe"), b"not a program");
        assert!(is(&fs, &format!("{fl25}/FL64.exe"), &fl25));
        assert_eq!(check_with(&fs, &fl25).version, "");

        // two installations: the user chooses
        fs.dir(&format!("{MAKER}/FL Studio 2026/Data"));
        fs.dir(&format!("{MAKER}/FL Studio 2026/Plugins/Fruity"));
        let two = check_with(&fs, MAKER);
        assert_eq!(two.status, Status::Several);
        assert_eq!(two.candidates.len(), 2);
        assert_eq!(two.folder, "");
        assert!(is(&fs, &format!("{MAKER}/FL Studio 2026"), &format!("{MAKER}/FL Studio 2026")));
    }

    #[test]
    fn fl_folder_finds_installations_on_mounted_drives() {
        let mut fs = tree();
        fs.dir("/root/windows/program files/IMAGE-LINE/FL Studio 2026/Data");
        fs.dir("/root/windows/program files/IMAGE-LINE/FL Studio 2026/Plugins/Fruity");
        // found on mounted drives (/media/<user>/<drive> too), nothing outside Program Files
        fs.dir("/root/media/me/Drive/Program Files/Image-Line/FL Studio 21/Data");
        fs.dir("/root/media/me/Drive/Program Files/Image-Line/FL Studio 21/Plugins/Fruity");
        let root = vec![ROOT.to_owned()];
        assert_eq!(on_mounted_drives_with(&fs, &root).len(), 2);
        let media = vec![format!("{ROOT}/media")];
        assert_eq!(on_mounted_drives_with(&fs, &media).len(), 1);
        assert!(on_mounted_drives_with(&fs, &[format!("{ROOT}/nothing")]).is_empty());
    }

    #[test]
    fn fl_folder_tells_user_data_and_everything_else() {
        let mut fs = tree();
        fs.dir("/root/Documents/Presets");
        fs.dir("/root/Documents/Settings");
        fs.dir("/root/media/me");
        assert_eq!(check_with(&fs, "/root/Documents").status, Status::UserData);
        assert_eq!(check_with(&fs, "/root/media/me").status, Status::NotFl);
        assert_eq!(check_with(&fs, "/root/gone").status, Status::Missing);
        assert_eq!(check_with(&fs, "").status, Status::Missing);
        // a file that is not a program: its folder is checked
        fs.file("/root/Documents/notes.txt", b"notes");
        assert_eq!(check_with(&fs, "/root/Documents/notes.txt").status, Status::UserData);
        // macOS' application bundle
        fs.dir("/root/Applications/FL Studio.app/Contents/Resources/FL/Data");
        fs.dir("/root/Applications/FL Studio.app/Contents/Resources/FL/Plugins/Fruity");
        assert!(is(&fs, "/root/Applications/FL Studio.app", "/root/Applications/FL Studio.app/Contents/Resources/FL"));
    }

    #[test]
    fn fl_folder_version_comes_from_the_resource() {
        let mut exe = vec![0u8; 64];
        let info = [0xBDu8, 0x04, 0xEF, 0xFE, 0, 0, 1, 0, 1, 0, 26, 0, 0x16, 0x16, 7, 0];
        exe[16..16 + info.len()].copy_from_slice(&info);
        assert_eq!(version_of(&exe), "26.1.7.5654");
        assert_eq!(version_of(&[]), "");
        // needs the signature, struct version 1.0 and the whole 24-byte header
        assert_eq!(version_of(&info), "");
        let mut no_struct_version = exe.clone();
        no_struct_version[22] = 2;
        assert_eq!(version_of(&no_struct_version), "");
        // a version resource at the very end of the buffer
        let short = [0xBDu8, 0x04, 0xEF, 0xFE, 0, 0, 1, 0, 1, 0, 26, 0, 0x16, 0x16, 7, 0];
        assert_eq!(version_of(&short), "");
    }

    // A temporary directory tree, removed when the test ends.
    struct TempTree {
        path: PathBuf,
    }

    impl TempTree {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!("lynx-ui-g-real-files-{}-{nanos}", std::process::id()));
            std::fs::create_dir_all(&path).expect("temp folder");
            TempTree { path }
        }

        fn join(&self, rel: &str) -> PathBuf {
            self.path.join(rel)
        }

        fn dir(&self, rel: &str) -> PathBuf {
            let p = self.join(rel);
            std::fs::create_dir_all(&p).expect("folder");
            p
        }

        fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let p = self.join(rel);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).expect("folder");
            }
            std::fs::write(&p, bytes).expect("file");
            p
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    // Takes every permission from a path, and gives the usual ones back when dropped.
    #[cfg(unix)]
    struct NoAccess(PathBuf);

    #[cfg(unix)]
    impl NoAccess {
        fn new(path: &Path) -> Self {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).expect("chmod");
            NoAccess(path.to_path_buf())
        }
    }

    #[cfg(unix)]
    impl Drop for NoAccess {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    // RealFiles against a real tree: names in another case, a version resource, a part nobody may read.
    #[test]
    fn real_files_reads_a_folder_tree_on_disk() {
        let tree = TempTree::new();
        let fl = tree.dir("Drive/Program Files/Image-Line/FL Studio 2025");
        tree.dir("Drive/Program Files/Image-Line/FL Studio 2025/data");
        tree.dir("Drive/Program Files/Image-Line/FL Studio 2025/PLUGINS/Fruity");
        let mut exe = vec![0u8; 64];
        let info = [0xBDu8, 0x04, 0xEF, 0xFE, 0, 0, 1, 0, 1, 0, 26, 0, 0x16, 0x16, 7, 0];
        exe[16..16 + info.len()].copy_from_slice(&info);
        tree.file("Drive/Program Files/Image-Line/FL Studio 2025/fl64.EXE", &exe);

        // Data, Plugins and FL64.exe are found although their names differ in case.
        let c = check(&text(&fl));
        assert_eq!(c.status, Status::Ok);
        assert_eq!(c.folder, text(&fl));
        assert_eq!(c.version, "26.1.7.5654");
        assert_eq!(c.missing, "");

        // One folder above, "Image-Line", finds the single installation.
        let maker = tree.join("Drive/Program Files/Image-Line");
        assert_eq!(check(&text(&maker)).folder, text(&fl));
        // Mounted drives: "Drive" is a mount under the given root.
        assert_eq!(on_mounted_drives(&[text(&tree.path)]), vec![text(&fl)]);

        // Nothing there.
        assert_eq!(check(&text(&tree.join("gone"))).status, Status::Missing);

        #[cfg(unix)]
        {
            // A part nobody may read: the installation is accepted, the part is named.
            let data = tree.join("Drive/Program Files/Image-Line/FL Studio 2025/data");
            let guard = NoAccess::new(&data);
            if std::fs::read_dir(&data).is_err() {
                // (not as root, who reads it anyway)
                let c = check(&text(&fl));
                assert_eq!(c.status, Status::Ok);
                assert_eq!(c.missing, "Data");
            }
            drop(guard);

            // The folder itself nobody may read.
            let guard = NoAccess::new(&fl);
            if std::fs::read_dir(&fl).is_err() {
                assert_eq!(check(&text(&fl)).status, Status::NotReadable);
            }
            drop(guard);
        }
    }

    #[test]
    fn fl_folder_reports_what_it_cannot_read() {
        let mut fs = tree();
        let fl25 = format!("{MAKER}/FL Studio 2025");
        fs.file(&format!("{fl25}/FL64.exe"), b"not a program");
        // Data there but not listable: the installation is accepted, the part is named
        fs.deny(&format!("{fl25}/data"));
        let partly = check_with(&fs, &fl25);
        assert_eq!(partly.status, Status::Ok);
        assert_eq!(partly.missing, "Data");
        assert_eq!(partly.folder, fl25);

        // the folder itself: nothing may enter it
        fs.deny(&fl25);
        assert_eq!(check_with(&fs, &fl25).status, Status::NotReadable);
        assert_eq!(check_with(&fs, &format!("{fl25}/data")).status, Status::NotReadable);

        // a folder on the way
        let mut fs = tree();
        fs.deny(MAKER);
        assert_eq!(check_with(&fs, &fl25).status, Status::NotReadable);
        assert!(on_mounted_drives_with(&fs, &[ROOT.to_owned()]).is_empty());
    }
}
