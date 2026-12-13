//! Port of the pure file part of `src/ui/AudioClipboard.cpp`: the editor clipboard's folder, whether there is audio,
//! which bytes a WAV save takes, and FL's " (2)", " (3)"... name choice. Encoding the WAV and the system CF_WAVE
//! clipboard are the engine's / the OS's.

use std::path::{Path, PathBuf};

/// FL's Browser folder "Clipboard files": `<settings>/Presets/Clipboard files`.
pub fn folder(settings_folder: &Path) -> PathBuf {
    settings_folder.join("Presets").join("Clipboard files")
}

/// Whether Tools › Clipboard has audio: the Windows system wave, or something in the editor.
pub fn has_audio(system_wave_available: bool, editor_empty: bool) -> bool {
    system_wave_available || !editor_empty
}

/// What "Save audio clipboard to browser" saves: the system's wave first, else the editor's encoded WAV (empty when the
/// editor is empty).
pub fn wav(system_wave: Option<Vec<u8>>, editor: &[u8], encode: impl FnOnce(&[u8]) -> Vec<u8>) -> Vec<u8> {
    if let Some(system) = system_wave {
        if !system.is_empty() {
            return system;
        }
    }
    if editor.is_empty() {
        return Vec::new();
    }
    encode(editor)
}

/// JUCE's `getNonexistentChildFile (base, extension, false)`: `base.ext`, else `base1.ext`, `base2.ext`...
pub fn nonexistent_child(dir: &Path, base: &str, extension: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let ext = if extension.starts_with('.') { extension.to_owned() } else { format!(".{extension}") };
    let mut candidate = dir.join(format!("{base}{ext}"));
    let mut n = 1;
    while exists(&candidate) {
        candidate = dir.join(format!("{base}{n}{ext}"));
        n += 1;
    }
    candidate
}

/// Writes `data` as `base_name` + `extension` into `dir`, choosing a free name. None when the folder could not be made,
/// there is no data, or the write failed.
pub fn save(
    dir: &Path,
    base_name: &str,
    extension: &str,
    data: &[u8],
    exists: impl Fn(&Path) -> bool,
    write: impl FnOnce(&Path, &[u8]) -> bool,
) -> Option<PathBuf> {
    if std::fs::create_dir_all(dir).is_err() || data.is_empty() {
        return None;
    }
    let file = nonexistent_child(dir, base_name, extension, exists);
    write(&file, data).then_some(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_folder_and_audio() {
        assert_eq!(folder(Path::new("/s")), PathBuf::from("/s/Presets/Clipboard files"));
        assert!(has_audio(true, true));
        assert!(has_audio(false, false));
        assert!(!has_audio(false, true));
    }

    #[test]
    fn wav_prefers_the_system_clipboard() {
        let mut encoded = 0;
        assert_eq!(wav(Some(vec![1, 2]), &[3], |_| { encoded += 1; vec![9] }), vec![1, 2]);
        assert_eq!(encoded, 0);
        assert_eq!(wav(None, &[3], |e| { encoded += 1; e.to_vec() }), vec![3]);
        assert_eq!(encoded, 1);
        assert_eq!(wav(Some(Vec::new()), &[], |_| vec![9]), Vec::<u8>::new());
    }

    #[test]
    fn free_names_and_saving() {
        let dir = Path::new("/p");
        let taken = |p: &Path| matches!(p.file_name().and_then(|n| n.to_str()), Some("kick.wav" | "kick1.wav"));
        assert_eq!(nonexistent_child(dir, "kick", "wav", taken), PathBuf::from("/p/kick2.wav"));
        assert_eq!(nonexistent_child(dir, "snare", ".wav", |_| false), PathBuf::from("/p/snare.wav"));
        let written = std::cell::RefCell::new(Vec::new());
        let temp = std::env::temp_dir().join(format!("lynx-audio-clipboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        let out = save(&temp, "kick", "wav", &[1, 2], taken, |p, d| {
            written.borrow_mut().push((p.to_path_buf(), d.to_vec()));
            true
        });
        assert_eq!(out, Some(temp.join("kick2.wav")));
        assert_eq!(written.borrow().len(), 1);
        assert_eq!(save(&temp, "kick", "wav", &[], taken, |_, _| true), None);
        assert_eq!(save(&temp, "kick", "wav", &[1], taken, |_, _| false), None);
        let _ = std::fs::remove_dir_all(&temp);
    }
}
