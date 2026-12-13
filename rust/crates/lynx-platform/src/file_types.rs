//! Port of the pure text parts of `src/platform/FileTypes.cpp`: the AppImage desktop entry LYNX writes.
//! Registering file types (the Windows registry, the desktop databases) is OS side effect and stays in the C++ UI.

/// FL's "Get properties" is offered on Windows only.
pub const FILE_PROPERTIES: bool = cfg!(windows);

pub const ENTRY_NAME: &str = "com.lynx_share.LYNX.desktop";
pub const ENTRY_MARKER: &str = "X-LYNX-AppImage=true";

pub const DEFAULT_ENTRY_TEXT: &str = "[Desktop Entry]\nType=Application\nName=LYNX SHARE\nIcon=lynx\nTerminal=false\n\
                                       Categories=AudioVideo;Audio;Midi;Music;Sequencer;\nMimeType=application/x-lynx-project;\n";

/// The Exec= value for one path: quoted with ", \\, ` and $ escaped, then backslashes doubled again (the desktop
/// file's own string escaping) and % doubled (field codes).
pub fn quoted(path: &str) -> String {
    let inner = path.replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
    let quoted = format!("\"{inner}\"");
    quoted.replace('\\', "\\\\").replace('%', "%%")
}

/// The desktop entry text after LYNX's lines are put in: the old Exec / TryExec / X-LYNX lines go, Exec and TryExec
/// follow the first line, the marker is last.
pub fn updated_entry_text(base: &str, app_image: &str) -> String {
    let text = if base.is_empty() { DEFAULT_ENTRY_TEXT } else { base };
    let mut lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();
    lines.retain(|l| !(l.starts_with("Exec=") || l.starts_with("TryExec=") || l.starts_with("X-LYNX-")));
    let exec = format!("Exec={} %F", quoted(app_image));
    let try_exec = format!("TryExec={app_image}");
    let at = lines.len().min(1);
    lines.insert(at, &exec);
    lines.insert(at + 1, &try_exec);
    lines.push(ENTRY_MARKER);
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_quoting() {
        assert_eq!(quoted("/home/u/LYNX.AppImage"), "\"/home/u/LYNX.AppImage\"");
        assert_eq!(quoted("/home/u/My Apps/LYNX.AppImage"), "\"/home/u/My Apps/LYNX.AppImage\"");
        // backslashes are escaped for the Exec quoting and again for the desktop entry
        assert_eq!(quoted("C:\\x"), "\"C:\\\\\\\\x\"");
        assert_eq!(quoted("/a%20b"), "\"/a%%20b\"");
        assert_eq!(quoted("/a$b`c\"d"), "\"/a\\\\$b\\\\`c\\\\\"d\"");
    }

    #[test]
    fn entry_text() {
        let text = updated_entry_text("", "/opt/LYNX.AppImage");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "[Desktop Entry]");
        assert_eq!(lines[1], "Exec=\"/opt/LYNX.AppImage\" %F");
        assert_eq!(lines[2], "TryExec=/opt/LYNX.AppImage");
        assert_eq!(*lines.last().unwrap(), ENTRY_MARKER);
        assert!(text.ends_with('\n'));
        // an existing entry: its old LYNX lines are replaced, the rest kept
        let old = "[Desktop Entry]\nName=Old\nExec=/old %F\nTryExec=/old\nX-LYNX-AppImage=true\nIcon=x\n";
        let text = updated_entry_text(old, "/new/LYNX.AppImage");
        assert!(!text.contains("Exec=/old"));
        assert!(!text.contains("TryExec=/old"));
        assert_eq!(text.matches(ENTRY_MARKER).count(), 1);
        assert!(text.contains("Name=Old") && text.contains("Icon=x"));
        assert!(text.starts_with("[Desktop Entry]\nExec="));
    }
}
