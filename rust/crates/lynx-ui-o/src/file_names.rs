//! The file-name rules the export windows share, from JUCE's `File`: `createLegalFileName`,
//! `hasFileExtension`, `withFileExtension` and `getFileNameWithoutExtension`.

/// `juce::File::createLegalFileName`: the characters no file name may hold become '_', and trailing
/// dots / spaces go.
pub fn legal_name(name: &str) -> String {
    lynx_platform::cross_clipboard::legal_file_name(name)
}

/// `hasFileExtension`: the file's last extension, compared without case (a leading dot in `wanted`
/// is allowed). A dotfile has none.
pub fn has_extension(path: &str, wanted: &str) -> bool {
    let wanted = wanted.trim_start_matches('.');
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(wanted))
}

/// `withFileExtension`: the last extension replaced, else added. A dotfile loses its dot, as in JUCE
/// (`/dir/.hidden` + `flm` is `/dir/.flm`).
pub fn with_extension(path: &str, extension: &str) -> String {
    let ext = extension.trim_start_matches('.');
    let dot = path.rfind('.');
    let separator = path.rfind(['/', '\\']);
    let mut out = match dot {
        Some(d) if Some(d) > separator => path[..d].to_string(),
        _ => path.to_string(),
    };
    if !ext.is_empty() {
        out.push('.');
        out.push_str(ext);
    }
    out
}

/// `getFileNameWithoutExtension`: up to the last dot (empty for a dotfile, as in JUCE).
pub fn without_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) => &name[..i],
        None => name,
    }
}

/// `getFileExtension`: from the last dot (with it); empty for no dot or a dotfile.
pub fn extension_with_dot(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 => &name[i..],
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // JUCE File's rules, as the export windows use them
    #[test]
    fn juce_file_name_rules() {
        assert_eq!(legal_name("a/b:c*?"), "a_b_c__");
        assert_eq!(legal_name("name... "), "name");
        assert_eq!(legal_name("Song - Track 1.wav"), "Song - Track 1.wav");

        assert!(has_extension("Song.dawproject", "dawproject"));
        assert!(has_extension("Song.DAWPROJECT", ".dawproject"));
        assert!(!has_extension("Song.flp", "dawproject"));
        assert!(!has_extension("noext", "dawproject"));
        assert!(!has_extension(".dawproject", "dawproject")); // a dotfile has no extension

        assert_eq!(with_extension("Song.flp", ".zip"), "Song.zip");
        assert_eq!(with_extension("noext", "flm"), "noext.flm");
        assert_eq!(with_extension("a.b.c", ".flm"), "a.b.flm");
        assert_eq!(with_extension("/dir/.hidden", "flm"), "/dir/.flm");
        assert_eq!(with_extension("x.", ".flm"), "x.flm");
        assert_eq!(with_extension("Song.flp", ""), "Song");

        assert_eq!(without_extension("kick.wav"), "kick");
        assert_eq!(without_extension("a.b.wav"), "a.b");
        assert_eq!(without_extension("noext"), "noext");
        assert_eq!(without_extension(".hidden"), "");

        assert_eq!(extension_with_dot("kick.wav"), ".wav");
        assert_eq!(extension_with_dot("a.b.wav"), ".wav");
        assert_eq!(extension_with_dot("noext"), "");
        assert_eq!(extension_with_dot(".hidden"), "");
    }
}
