//! The audio files LYNX loads as samples, by extension. Port of `core/SampleFiles.h`.
//!
//! wav, aif(f), flac, ogg, mp3, FL's WavPack (.wv) and speech files (.speech), Kontakt's .ncw,
//! and m4a / aac through the system's decoder. Every drop target and the Browser ask this one
//! list, so they all take what the Browser lists.

/// The known sample extensions, without their dot.
pub const SAMPLE_FILE_EXTENSIONS: [&str; 11] =
    ["wav", "aif", "aiff", "flac", "ogg", "mp3", "wv", "speech", "ncw", "m4a", "aac"];

fn without_dot(extension: &str) -> &str {
    extension.strip_prefix('.').unwrap_or(extension)
}

fn same_ignoring_case(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).all(|(x, y)| x.eq_ignore_ascii_case(&y))
}

/// `extension` (with or without its dot, any case) is one the system's decoder reads (M4A / AAC).
pub fn is_system_decoded_extension(extension: &str) -> bool {
    let extension = without_dot(extension);
    same_ignoring_case(extension, "m4a") || same_ignoring_case(extension, "aac")
}

/// The same list as a file chooser's wildcard (`*.wav;*.aif;...`).
pub fn sample_file_wildcard() -> String {
    SAMPLE_FILE_EXTENSIONS.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

/// The same list as the ";"-separated form a file extension check takes (`wav;aif;...`).
pub fn sample_file_extension_list() -> String {
    SAMPLE_FILE_EXTENSIONS.join(";")
}

/// `extension` with or without its leading dot, in any case ("WAV", ".wv").
pub fn is_sample_extension(extension: &str) -> bool {
    let extension = without_dot(extension);
    SAMPLE_FILE_EXTENSIONS.iter().any(|known| same_ignoring_case(extension, known))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit165_drop_targets_take_every_sample_the_browser_lists() {
        for ext in ["wv", ".wv", "WV", "wav", ".WAV", "aif", "aiff", "flac", "ogg", "mp3", "m4a", ".M4A", "aac"] {
            assert!(is_sample_extension(ext), "{ext}");
        }
        for ext in ["", ".", "mid", ".sf2", "flp", "wave", "w", "txt", "mp", "m4", "mp4", "m4v"] {
            assert!(!is_sample_extension(ext), "{ext}");
        }
        assert_eq!(SAMPLE_FILE_EXTENSIONS.len(), 11);
        for ext in ["m4a", ".m4a", "M4A", "aac", ".AAC"] {
            assert!(is_system_decoded_extension(ext), "{ext}");
        }
        for ext in ["wav", "mp3", "ogg", "flac", "mp4", "", "m4"] {
            assert!(!is_system_decoded_extension(ext), "{ext}");
        }
    }

    #[test]
    fn browser190vh_wildcards_list_the_same_extensions() {
        let split = |s: &str, strip: &str| -> std::collections::BTreeSet<String> {
            s.split(';')
                .map(|part| part.strip_prefix(strip).unwrap_or(part).to_string())
                .collect()
        };
        let source: std::collections::BTreeSet<String> =
            SAMPLE_FILE_EXTENSIONS.iter().map(|e| e.to_string()).collect();
        assert_eq!(split(&sample_file_wildcard(), "*."), source);
        assert_eq!(split(&sample_file_extension_list(), ""), source);
    }
}
