//! Port of `src/core/DesktopEntries.h`: Linux desktop entries (.desktop files) that start a given AppImage.
//! No JUCE.

fn lines(text: &str) -> Vec<&str> {
    text.split('\n').collect()
}

/// The value of key `key` (e.g. "Exec") in the [Desktop Entry] group of a .desktop file's text, or "".
pub fn value_of(text: &str, key: &str) -> String {
    let mut in_main = false;
    for line in lines(text) {
        let mut line = line.trim_end_matches(['\r', ' ', '\t']);
        line = line.trim_start_matches([' ', '\t']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main || line.len() <= key.len() || !line.starts_with(key) {
            continue;
        }
        let rest = line[key.len()..].trim_start_matches(' ');
        let Some(rest) = rest.strip_prefix('=') else { continue };
        return rest.trim_start_matches(' ').to_owned();
    }
    String::new()
}

/// The program an Exec= value runs: its first argument, after the two levels of the desktop entry spec.
pub fn program_of(exec: &str) -> String {
    let bytes = exec.as_bytes();
    let mut value: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 1;
            let c = bytes[i];
            match c {
                b's' => value.push(b' '),
                b'n' => value.push(b'\n'),
                b't' => value.push(b'\t'),
                b'r' => value.push(b'\r'),
                b'\\' => value.push(b'\\'),
                // (not a string escape: left for the quoting level)
                _ => {
                    value.push(b'\\');
                    value.push(c);
                }
            }
            i += 1;
            continue;
        }
        value.push(bytes[i]);
        i += 1;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < value.len() && value[i] == b' ' {
        i += 1;
    }
    if i < value.len() && value[i] == b'"' {
        i += 1;
        while i < value.len() && value[i] != b'"' {
            if value[i] == b'\\' && i + 1 < value.len() {
                i += 1;
            }
            out.push(value[i]);
            i += 1;
        }
        return String::from_utf8_lossy(&out).into_owned();
    }
    while i < value.len() && value[i] != b' ' {
        out.push(value[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether the entry `text` starts `app_image`: its Exec= runs that file, or its TryExec= names it.
pub fn starts_app_image(text: &str, app_image: &str) -> bool {
    starts_app_image_with_marker(text, app_image, "X-LYNX-AppImage=true")
}

/// As `starts_app_image`; entries marked with `own_marker` (a line of LYNX's own entry) never count.
pub fn starts_app_image_with_marker(text: &str, app_image: &str, own_marker: &str) -> bool {
    if app_image.is_empty() || (!own_marker.is_empty() && text.contains(own_marker)) {
        return false;
    }
    let ty = value_of(text, "Type");
    if ty != "Application" && !ty.is_empty() {
        return false;
    }
    program_of(&value_of(text, "Exec")) == app_image || value_of(text, "TryExec") == app_image
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues274_190qrTests.inc: issues190qr_278_appimage_manager_entries
    #[test]
    fn appimage_manager_entries() {
        let gear_lever = "[Desktop Entry]\nType=Application\nName=LYNX SHARE\nExec=/home/u/AppImages/lynx_share.appimage %F\n\
                          Icon=/home/u/AppImages/.icons/lynx_share\nX-AppImage-Version=0.1.31\n[Desktop Action Foo]\nExec=other\n";
        assert_eq!(value_of(gear_lever, "Exec"), "/home/u/AppImages/lynx_share.appimage %F");
        assert_eq!(value_of(gear_lever, "Name"), "LYNX SHARE");
        assert!(value_of(gear_lever, "Comment").is_empty());
        assert!(starts_app_image(gear_lever, "/home/u/AppImages/lynx_share.appimage"));
        assert!(!starts_app_image(gear_lever, "/home/u/AppImages/other.appimage"));
        assert!(!starts_app_image(gear_lever, ""));
        // LYNX's own entry never counts (its marker line), even though it starts the same file
        let own = "[Desktop Entry]\nType=Application\nExec=\"/home/u/AppImages/lynx_share.appimage\" %F\n\
                   TryExec=/home/u/AppImages/lynx_share.appimage\nX-LYNX-AppImage=true\n";
        assert!(!starts_app_image(own, "/home/u/AppImages/lynx_share.appimage"));
        assert!(starts_app_image_with_marker(own, "/home/u/AppImages/lynx_share.appimage", ""));
        // quoting and escapes
        assert_eq!(program_of("\"/home/u/My Apps/LYNX.AppImage\" %F"), "/home/u/My Apps/LYNX.AppImage");
        assert_eq!(program_of("\"/home/u/a\\\\\"b/LYNX.AppImage\" %F"), "/home/u/a\"b/LYNX.AppImage");
        assert_eq!(program_of("\"/home/u/My\\sApps/LYNX.AppImage\" %U"), "/home/u/My Apps/LYNX.AppImage");
        assert_eq!(program_of("/home/u/My\\sApps/LYNX.AppImage %U"), "/home/u/My");
        assert_eq!(program_of("env FOO=1 /x/LYNX.AppImage"), "env");
        assert!(starts_app_image(
            "[Desktop Entry]\r\nType=Application\r\nExec=\"/home/u/My Apps/LYNX.AppImage\" %F\r\n",
            "/home/u/My Apps/LYNX.AppImage"
        ));
        assert!(starts_app_image("[Desktop Entry]\nExec=wrapper\nTryExec=/opt/LYNX.AppImage\n", "/opt/LYNX.AppImage"));
        // an Exec in another group, or a link entry, is not one
        assert!(!starts_app_image("[Desktop Action New]\nExec=/opt/LYNX.AppImage\n", "/opt/LYNX.AppImage"));
        assert!(!starts_app_image("[Desktop Entry]\nType=Link\nExec=/opt/LYNX.AppImage\n", "/opt/LYNX.AppImage"));
    }
}
