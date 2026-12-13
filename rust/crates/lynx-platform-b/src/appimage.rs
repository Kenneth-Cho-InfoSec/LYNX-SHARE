//! Port of the AppImage part of `src/platform/FileTypes.cpp` (round 161, issue #278 round 190qr): LYNX running from an
//! AppImage adds its applications-menu entry, icon and `.lynx` MIME type under `~/.local/share` (no root), points them
//! at this AppImage, and removes them again on request.
//!
//! The directory rules and the entry text are pure ([`write_entry_at`] takes the three roots); the real functions
//! read the environment and touch the user's folders. Linux only, as in the C++ (`false` elsewhere).

use std::path::{Path, PathBuf};

pub const ENTRY_NAME: &str = "com.lynx_share.LYNX.desktop"; // = the AppStream id inside the AppImage
pub const MARKER: &str = "X-LYNX-AppImage=true";
/// A manager entry larger than this is not read (the C++ `64 * 1024`).
pub const MAX_MANAGER_ENTRY_BYTES: u64 = 64 * 1024;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// `$XDG_DATA_HOME` when it is an absolute path, else `~/.local/share` (a relative XDG value is ignored, as the
/// XDG spec and the C++ require).
pub fn data_home_from(xdg: Option<&std::ffi::OsStr>, home: &Path) -> PathBuf {
    match xdg {
        Some(v) if Path::new(v).is_absolute() => PathBuf::from(v),
        _ => home.join(".local/share"),
    }
}

pub fn data_home() -> PathBuf {
    data_home_from(std::env::var_os("XDG_DATA_HOME").as_deref(), &home())
}

/// `$APPIMAGE` when it is an absolute path of an existing file.
pub fn app_image_file_from(value: Option<&str>, exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let path = Path::new(value?);
    (path.is_absolute() && exists(path)).then(|| path.to_path_buf())
}

pub fn app_image_file() -> Option<PathBuf> {
    app_image_file_from(std::env::var("APPIMAGE").ok().as_deref(), Path::exists)
}

/// The mounted AppImage: `$APPDIR`, else two folders above `usr/bin/LYNX`.
pub fn app_dir_from(appdir: Option<&str>, current_exe: Option<&Path>) -> PathBuf {
    if let Some(dir) = appdir {
        let p = Path::new(dir);
        if p.is_absolute() && p.is_dir() {
            return p.to_path_buf();
        }
    }
    current_exe.and_then(Path::parent).and_then(Path::parent).and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default()
}

pub fn app_dir() -> PathBuf {
    app_dir_from(std::env::var("APPDIR").ok().as_deref(), std::env::current_exe().ok().as_deref())
}

pub fn entry_file_in(data_home: &Path) -> PathBuf {
    data_home.join("applications").join(ENTRY_NAME)
}

pub fn mime_file_in(data_home: &Path) -> PathBuf {
    data_home.join("mime/packages/lynx-mime.xml")
}

pub fn icon_file_in(data_home: &Path) -> PathBuf {
    data_home.join("icons/hicolor/256x256/apps/lynx.png")
}

/// Whether LYNX's own menu entry is installed: its file carries the marker.
pub fn menu_entry_installed_at(entry: &Path) -> bool {
    std::fs::read_to_string(entry).map(|text| text.contains(MARKER)).unwrap_or(false)
}

/// The entry another program (Gear Lever, AppImageLauncher, appimaged) made for this AppImage, else None. `own_entry`
/// is skipped, and entries over 64 KiB are not read.
pub fn manager_entry_in(folder: &Path, own_entry: &Path, app_image: &Path) -> Option<PathBuf> {
    if app_image.as_os_str().is_empty() {
        return None;
    }
    let app_image = app_image.to_string_lossy();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "desktop").unwrap_or(false) && p.is_file())
        .collect();
    entries.sort();
    for file in entries {
        if file == own_entry || std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0) > MAX_MANAGER_ENTRY_BYTES {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&file) {
            if lynx_platform::desktop_entries::starts_app_image(&text, &app_image) {
                return Some(file);
            }
        }
    }
    None
}

/// Whether this OS has AppImages (Linux / BSD; false elsewhere, where the C++ compiles these out).
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd"))]
pub const APPIMAGE_OS: bool = true;
#[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd")))]
pub const APPIMAGE_OS: bool = false;

pub fn running_as_appimage() -> bool {
    APPIMAGE_OS && app_image_file().is_some()
}

pub fn app_image_menu_entry_installed() -> bool {
    APPIMAGE_OS && menu_entry_installed_at(&entry_file_in(&data_home()))
}

pub fn app_image_in_menu_by_manager() -> bool {
    if !APPIMAGE_OS {
        return false;
    }
    match app_image_file() {
        Some(app_image) => {
            let data = data_home();
            manager_entry_in(&data.join("applications"), &entry_file_in(&data), &app_image).is_some()
        }
        None => false,
    }
}

/// Writes LYNX's menu entry for `app_image` (and copies the icon / MIME file when the AppImage has them). `app_dir` is
/// the mounted AppImage, `data_home` the user's data folder. Returns whether the entry was written.
pub fn write_entry_at(app_image: &Path, app_dir: &Path, data_home: &Path) -> std::io::Result<bool> {
    let template = std::fs::read_to_string(app_dir.join(ENTRY_NAME)).unwrap_or_default();
    let text = lynx_platform::file_types::updated_entry_text(&template, &app_image.to_string_lossy());
    let entry = entry_file_in(data_home);
    if let Some(parent) = entry.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&entry, text)?;
    let icon = app_dir.join("lynx.png");
    if icon.is_file() {
        let target = icon_file_in(data_home);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::copy(&icon, &target);
    }
    let mime = app_dir.join("usr/share/mime/packages/lynx-mime.xml");
    if mime.is_file() {
        let target = mime_file_in(data_home);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::copy(&mime, &target);
    }
    Ok(true)
}

/// Runs the desktop database tools when they are installed (both optional: the desktop picks the files up at its next
/// scan).
pub fn refresh_desktop_databases(data_home: &Path) {
    for (tool, folder) in [("update-mime-database", data_home.join("mime")), ("update-desktop-database", data_home.join("applications"))] {
        if let Ok(mut child) = std::process::Command::new(tool).arg(&folder).spawn() {
            let _ = child.wait();
        }
    }
}

/// The entry, MIME file and icon LYNX installed, removed (the icon stays when the `.tar.gz` install also has a menu
/// entry that uses it).
fn remove_entry_at(data_home: &Path) {
    let _ = std::fs::remove_file(entry_file_in(data_home));
    let _ = std::fs::remove_file(mime_file_in(data_home));
    if !data_home.join("applications/lynx.desktop").is_file() {
        let _ = std::fs::remove_file(icon_file_in(data_home));
    }
}

/// The menu-entry decision with explicit roots (`app_image` None = not an AppImage; `on` fails then). An AppImage
/// manager's entry for the same file means nothing is written (issue #278: no second menu entry); removing keeps the
/// icon of a `.tar.gz` install.
pub fn set_menu_entry_at(on: bool, app_image: Option<&Path>, app_dir: &Path, data_home: &Path) -> bool {
    if on {
        let Some(app_image) = app_image else { return false };
        if manager_entry_in(&data_home.join("applications"), &entry_file_in(data_home), app_image).is_some() {
            return true;
        }
        return write_entry_at(app_image, app_dir, data_home).unwrap_or(false);
    }
    if !menu_entry_installed_at(&entry_file_in(data_home)) {
        return true;
    }
    remove_entry_at(data_home);
    refresh_desktop_databases(data_home);
    true
}

/// Adds (`on`) or removes LYNX's AppImage menu entry. `on` fails when this is no AppImage; when an AppImage manager
/// already has an entry for it, nothing is written (issue #278: no second menu entry).
pub fn set_app_image_menu_entry(on: bool) -> bool {
    if !APPIMAGE_OS {
        return false;
    }
    set_menu_entry_at(on, app_image_file().as_deref(), &app_dir(), &data_home())
}

/// The AppImage part of `registerFileTypes`: an AppImage manager's own entry means LYNX's goes; a moved or replaced
/// AppImage is followed.
/// What `registerFileTypes` does with LYNX's own AppImage entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follow {
    /// an AppImage manager already has an entry for this AppImage: LYNX's goes (no second menu entry)
    RemoveOwnEntry,
    /// the AppImage moved or was replaced: the entry points at it again
    Rewrite,
    /// the entry is current (or is not LYNX's): nothing
    Nothing,
}

/// The follow-on-move decision: only an installed LYNX entry is looked at; a manager entry wins over the TryExec
/// check.
pub fn follow_action(entry_installed: bool, manager_entry: bool, entry_text: &str, app_image: &Path) -> Follow {
    if !entry_installed {
        return Follow::Nothing;
    }
    if manager_entry {
        return Follow::RemoveOwnEntry;
    }
    let try_exec = format!("TryExec={}\n", app_image.to_string_lossy());
    if !entry_text.contains(&try_exec) {
        Follow::Rewrite
    } else {
        Follow::Nothing
    }
}

/// `registerFileTypes`' AppImage follow with explicit roots: an AppImage manager's entry removes LYNX's own, a
/// moved or replaced AppImage rewrites it (and refreshes the desktop databases, as the C++ `writeEntry` does),
/// anything else is left alone. Returns the decision taken.
pub fn register_at(app_image: Option<&Path>, app_dir: &Path, data_home: &Path) -> Follow {
    let Some(app_image) = app_image else { return Follow::Nothing };
    let entry = entry_file_in(data_home);
    let entry_text = std::fs::read_to_string(&entry).unwrap_or_default();
    let installed = entry_text.contains(MARKER);
    if !installed {
        return Follow::Nothing;
    }
    let manager = manager_entry_in(&data_home.join("applications"), &entry, app_image).is_some();
    match follow_action(installed, manager, &entry_text, app_image) {
        Follow::RemoveOwnEntry => {
            let _ = std::fs::remove_file(&entry);
            refresh_desktop_databases(data_home);
            Follow::RemoveOwnEntry
        }
        Follow::Rewrite => {
            let _ = write_entry_at(app_image, app_dir, data_home);
            refresh_desktop_databases(data_home);
            Follow::Rewrite
        }
        Follow::Nothing => Follow::Nothing,
    }
}

pub fn register_file_types() {
    if APPIMAGE_OS {
        let _ = register_at(app_image_file().as_deref(), &app_dir(), &data_home());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-appimage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_appimage_is_an_absolute_existing_file() {
        let exists = |p: &Path| p == Path::new("/opt/LYNX.AppImage");
        assert_eq!(app_image_file_from(Some("/opt/LYNX.AppImage"), exists), Some(PathBuf::from("/opt/LYNX.AppImage")));
        assert_eq!(app_image_file_from(Some("relative/LYNX.AppImage"), exists), None);
        assert_eq!(app_image_file_from(Some("/opt/other.AppImage"), exists), None);
        assert_eq!(app_image_file_from(None, exists), None);
    }

    #[test]
    fn data_home_takes_only_an_absolute_xdg_value() {
        let home = Path::new("/home/u");
        assert_eq!(data_home_from(Some(std::ffi::OsStr::new("/custom/data")), home), PathBuf::from("/custom/data"));
        assert_eq!(data_home_from(Some(std::ffi::OsStr::new("relative/data")), home), PathBuf::from("/home/u/.local/share"));
        assert_eq!(data_home_from(Some(std::ffi::OsStr::new("")), home), PathBuf::from("/home/u/.local/share"));
        assert_eq!(data_home_from(None, home), PathBuf::from("/home/u/.local/share"));
        assert_eq!(data_home_from(None, Path::new("")), PathBuf::from(".local/share"));
        // an empty or relative $APPIMAGE is no AppImage at all
        let never = |_: &Path| false;
        assert_eq!(app_image_file_from(Some(""), never), None);
        assert_eq!(app_image_file_from(Some("/LYNX.AppImage"), never), None);
    }

    #[test]
    fn app_dir_prefers_appdir_then_goes_three_up_from_usr_bin() {
        let dir = temp("appdir");
        assert_eq!(app_dir_from(dir.to_str(), None), dir);
        // not a directory: fall through
        assert_eq!(
            app_dir_from(Some("/does/not/exist"), Some(Path::new("/mnt/x/usr/bin/LYNX"))),
            PathBuf::from("/mnt/x")
        );
        assert_eq!(app_dir_from(None, Some(Path::new("/mnt/x/usr/bin/LYNX"))), PathBuf::from("/mnt/x"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_manager_entry_starts_the_appimage_and_ours_does_not_count() {
        let data = temp("manager");
        let apps = data.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        let app_image = Path::new("/home/u/AppImages/lynx_share.appimage");
        let own = entry_file_in(&data);
        std::fs::write(
            &own,
            format!("[Desktop Entry]\nType=Application\nExec=\"{}\" %F\nTryExec={}\n{MARKER}\n", app_image.display(), app_image.display()),
        )
        .unwrap();
        assert!(manager_entry_in(&apps, &own, app_image).is_none());
        let gear = apps.join("gear-lever.desktop");
        std::fs::write(&gear, format!("[Desktop Entry]\nType=Application\nExec={} %F\n", app_image.display())).unwrap();
        assert_eq!(manager_entry_in(&apps, &own, app_image), Some(gear.clone()));
        assert!(manager_entry_in(&apps, &own, Path::new("/other.AppImage")).is_none());
        // over 64 KiB is not read; exactly 64 KiB still is
        let big = apps.join("big.desktop");
        let mut text = format!("[Desktop Entry]\nType=Application\nExec={} %F\n", app_image.display());
        text.push_str(&"#".repeat((MAX_MANAGER_ENTRY_BYTES as usize) + 1 - text.len()));
        std::fs::write(&big, text).unwrap();
        let _ = std::fs::remove_file(&gear);
        assert!(manager_entry_in(&apps, &own, app_image).is_none());
        let mut exact = format!("[Desktop Entry]\nType=Application\nExec={} %F\n", app_image.display());
        exact.push_str(&"#".repeat((MAX_MANAGER_ENTRY_BYTES as usize) - exact.len()));
        assert_eq!(exact.len() as u64, MAX_MANAGER_ENTRY_BYTES);
        std::fs::write(&big, exact).unwrap();
        assert_eq!(manager_entry_in(&apps, &own, app_image), Some(big.clone()));
        // a directory named *.desktop and other extensions are skipped, not read
        std::fs::remove_file(&big).unwrap();
        std::fs::create_dir_all(apps.join("dir.desktop")).unwrap();
        std::fs::write(apps.join("notes.txt"), format!("Exec={} %F\n", app_image.display())).unwrap();
        assert!(manager_entry_in(&apps, &own, app_image).is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn writing_the_entry_fills_the_template_and_copies_the_extras() {
        let data = temp("write-data");
        let app_dir = temp("write-appdir");
        std::fs::write(app_dir.join(ENTRY_NAME), "[Desktop Entry]\nName=Old\nExec=/old %F\nTryExec=/old\nX-LYNX-AppImage=true\nIcon=x\n").unwrap();
        std::fs::write(app_dir.join("lynx.png"), b"png").unwrap();
        std::fs::create_dir_all(app_dir.join("usr/share/mime/packages")).unwrap();
        std::fs::write(app_dir.join("usr/share/mime/packages/lynx-mime.xml"), b"<mime/>").unwrap();
        let app_image = Path::new("/opt/LYNX.AppImage");
        assert!(write_entry_at(app_image, &app_dir, &data).unwrap());
        let text = std::fs::read_to_string(entry_file_in(&data)).unwrap();
        assert!(text.contains("Exec=\"/opt/LYNX.AppImage\" %F"));
        assert!(text.contains("TryExec=/opt/LYNX.AppImage"));
        assert!(text.contains("Name=Old") && !text.contains("Exec=/old"));
        assert_eq!(text.matches(MARKER).count(), 1);
        assert_eq!(std::fs::read(icon_file_in(&data)).unwrap(), b"png");
        assert_eq!(std::fs::read(mime_file_in(&data)).unwrap(), b"<mime/>");
        assert!(menu_entry_installed_at(&entry_file_in(&data)));
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn removing_keeps_the_icon_of_a_tarball_install() {
        let data = temp("remove");
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::create_dir_all(icon_file_in(&data).parent().unwrap()).unwrap();
        std::fs::write(entry_file_in(&data), format!("[Desktop Entry]\n{MARKER}\n")).unwrap();
        std::fs::write(icon_file_in(&data), b"png").unwrap();
        std::fs::write(data.join("applications/lynx.desktop"), "[Desktop Entry]\n").unwrap();
        remove_entry_at(&data);
        assert!(!entry_file_in(&data).exists());
        assert!(icon_file_in(&data).exists());
        // without the tarball entry the icon goes too
        std::fs::write(entry_file_in(&data), format!("[Desktop Entry]\n{MARKER}\n")).unwrap();
        let _ = std::fs::remove_file(data.join("applications/lynx.desktop"));
        remove_entry_at(&data);
        assert!(!icon_file_in(&data).exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn following_a_moved_appimage_and_a_manager_entry() {
        let app_image = Path::new("/opt/LYNX.AppImage");
        // not installed: nothing to do
        assert_eq!(follow_action(false, true, "", app_image), Follow::Nothing);
        // a manager entry wins, even when the TryExec is current
        let current = format!("{MARKER}\nTryExec={}\n", app_image.display());
        assert_eq!(follow_action(true, true, &current, app_image), Follow::RemoveOwnEntry);
        // moved: the TryExec names another file
        assert_eq!(follow_action(true, false, &format!("{MARKER}\nTryExec=/old/LYNX.AppImage\n"), app_image), Follow::Rewrite);
        // current
        assert_eq!(follow_action(true, false, &current, app_image), Follow::Nothing);
    }

    #[test]
    fn a_missing_template_falls_back_to_the_default_entry() {
        let data = temp("default-entry-data");
        let app_dir = temp("default-entry-appdir"); // no ENTRY_NAME file inside
        let app_image = Path::new("/opt/LYNX.AppImage");
        assert!(write_entry_at(app_image, &app_dir, &data).unwrap());
        let text = std::fs::read_to_string(entry_file_in(&data)).unwrap();
        assert!(text.contains("Exec=\"/opt/LYNX.AppImage\" %F"), "{text}");
        assert!(text.contains(&format!("TryExec={}\n", app_image.display())), "{text}");
        assert!(text.contains(MARKER), "{text}");
        assert!(text.contains("Name="), "{text}");
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn registering_follows_a_moved_appimage_and_yields_to_a_manager() {
        let data = temp("register-data");
        let app_dir = temp("register-appdir");
        std::fs::write(app_dir.join(ENTRY_NAME), "[Desktop Entry]\nName=LYNX\n").unwrap();
        std::fs::create_dir_all(data.join("applications")).unwrap();
        let app_image = Path::new("/opt/New/LYNX.AppImage");
        // not an AppImage: nothing, even with an installed entry lying around
        std::fs::write(entry_file_in(&data), format!("[Desktop Entry]\n{MARKER}\nTryExec=/old/LYNX.AppImage\n")).unwrap();
        assert_eq!(register_at(None, &app_dir, &data), Follow::Nothing);
        assert!(entry_file_in(&data).exists());
        // moved: the entry is rewritten to point at the new file
        assert_eq!(register_at(Some(app_image), &app_dir, &data), Follow::Rewrite);
        let text = std::fs::read_to_string(entry_file_in(&data)).unwrap();
        assert!(text.contains("TryExec=/opt/New/LYNX.AppImage\n"), "{text}");
        // current now: a second registration does nothing
        assert_eq!(register_at(Some(app_image), &app_dir, &data), Follow::Nothing);
        // a manager's entry for the same AppImage removes LYNX's own
        std::fs::write(data.join("applications/manager.desktop"), format!("[Desktop Entry]\nExec={} %F\n", app_image.display())).unwrap();
        assert_eq!(register_at(Some(app_image), &app_dir, &data), Follow::RemoveOwnEntry);
        assert!(!entry_file_in(&data).exists());
        // an entry without our marker is never touched
        std::fs::write(entry_file_in(&data), "[Desktop Entry]\nName=Theirs\n").unwrap();
        assert_eq!(register_at(Some(app_image), &app_dir, &data), Follow::Nothing);
        assert_eq!(std::fs::read_to_string(entry_file_in(&data)).unwrap(), "[Desktop Entry]\nName=Theirs\n");
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&app_dir);
    }

    #[test]
    fn the_manager_entry_prevents_a_second_one() {
        let data = temp("set-data");
        let app_dir = temp("set-appdir");
        let app_image = Path::new("/opt/LYNX.AppImage");
        std::fs::create_dir_all(data.join("applications")).unwrap();
        std::fs::write(app_dir.join(ENTRY_NAME), "[Desktop Entry]\nName=LYNX\n").unwrap();
        // a manager's entry for the same AppImage: on is true but nothing is written
        std::fs::write(data.join("applications/manager.desktop"), format!("[Desktop Entry]\nType=Application\nExec={} %F\n", app_image.display())).unwrap();
        assert!(set_menu_entry_at(true, Some(app_image), &app_dir, &data));
        assert!(!entry_file_in(&data).exists());
        // without it the entry is written
        let _ = std::fs::remove_file(data.join("applications/manager.desktop"));
        assert!(set_menu_entry_at(true, Some(app_image), &app_dir, &data));
        assert!(menu_entry_installed_at(&entry_file_in(&data)));
        // no AppImage: on fails, off is fine
        assert!(!set_menu_entry_at(true, None, &app_dir, &data));
        assert!(set_menu_entry_at(false, None, &app_dir, &data));
        assert!(!entry_file_in(&data).exists());
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&app_dir);
    }
}
