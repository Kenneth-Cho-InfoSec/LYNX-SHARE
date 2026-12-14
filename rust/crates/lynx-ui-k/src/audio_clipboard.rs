//! The audio editor's clipboard, shared by every editor window (copy in one, paste in another).
//!
//! Port of `src/ui/AudioClipboard.h` / `.cpp` without JUCE's `File`: the clipboard audio, the WAV it saves, the
//! system clipboard's audio (Windows' CF_WAVE) behind [`SystemClipboard`], and the "Clipboard files" browser folder
//! with its unique file names.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use lynx_engine::audio_edit as ae;

fn clipboard() -> &'static Mutex<ae::Audio> {
    static CLIP: OnceLock<Mutex<ae::Audio>> = OnceLock::new();
    CLIP.get_or_init(|| Mutex::new(ae::Audio::new()))
}

/// The clipboard audio (one for every editor window).
pub fn editor() -> MutexGuard<'static, ae::Audio> {
    clipboard().lock().unwrap_or_else(|e| e.into_inner())
}

/// The system clipboard's audio, if the platform has one.
pub trait SystemClipboard {
    /// The clipboard's WAVE bytes.
    fn wave(&self) -> Option<Vec<u8>>;
    fn has_wave(&self) -> bool;
}

/// A platform without a system audio clipboard.
pub struct NoSystemClipboard;

impl SystemClipboard for NoSystemClipboard {
    fn wave(&self) -> Option<Vec<u8>> {
        None
    }
    fn has_wave(&self) -> bool {
        false
    }
}

/// The system clipboard of this platform.
pub fn system_clipboard() -> Box<dyn SystemClipboard> {
    #[cfg(windows)]
    {
        Box::new(WindowsClipboard)
    }
    #[cfg(not(windows))]
    {
        Box::new(NoSystemClipboard)
    }
}

/// The clipboard as a WAV (32-bit float): the system clipboard's when it has one, else the editor's. Empty when
/// there is nothing.
pub fn wav_with(system: &dyn SystemClipboard) -> Vec<u8> {
    if let Some(wave) = system.wave() {
        if !wave.is_empty() {
            return wave;
        }
    }
    let audio = editor().clone();
    if audio.empty() {
        return Vec::new();
    }
    let mut doc = ae::Document::new();
    doc.audio = audio;
    ae::encode_wav(&doc, ae::WavFormat::Float32)
}

/// [`wav_with`] with this platform's system clipboard.
pub fn wav() -> Vec<u8> {
    wav_with(system_clipboard().as_ref())
}

pub fn has_audio_with(system: &dyn SystemClipboard) -> bool {
    system.has_wave() || !editor().empty()
}

pub fn has_audio() -> bool {
    has_audio_with(system_clipboard().as_ref())
}

/// FL's Browser folder "Clipboard files": the user's `Presets\Clipboard files`.
pub fn folder() -> PathBuf {
    lynx_platform::paths::settings_file("Presets").join("Clipboard files")
}

/// The first free name in `dir`: `base.ext`, then `base (2).ext`, `base (3).ext`…
pub fn free_name(dir: &Path, base_name: &str, extension: &str) -> PathBuf {
    let ext = extension.trim_start_matches('.');
    let with_ext = |n: &str| if ext.is_empty() { n.to_string() } else { format!("{n}.{ext}") };
    let first = dir.join(with_ext(base_name));
    if !first.exists() {
        return first;
    }
    let mut n = 2u32;
    loop {
        let candidate = dir.join(with_ext(&format!("{base_name} ({n})")));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Writes `data` as `base_name` + `extension` into [`folder`], with " (2)", " (3)"… when the name is taken. Returns
/// the file written (folder not created / write failed: none).
pub fn save(base_name: &str, extension: &str, data: &[u8]) -> Option<PathBuf> {
    let dir = folder();
    if std::fs::create_dir_all(&dir).is_err() || data.is_empty() {
        return None;
    }
    let file = free_name(&dir, base_name, extension);
    std::fs::write(&file, data).ok()?;
    Some(file)
}

// The Windows clipboard's CF_WAVE (the host has no clipboard in this crate).
#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    pub const CF_WAVE: u32 = 12;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn GetClipboardData(format: u32) -> *mut c_void;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalLock(handle: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(handle: *mut c_void) -> i32;
        fn GlobalSize(handle: *mut c_void) -> usize;
    }

    /// The clipboard's WAVE bytes.
    pub fn wave() -> Option<Vec<u8>> {
        unsafe {
            if IsClipboardFormatAvailable(CF_WAVE) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
                return None;
            }
            let mut out = None;
            let memory = GetClipboardData(CF_WAVE);
            if !memory.is_null() {
                let p = GlobalLock(memory) as *const u8;
                if !p.is_null() {
                    let size = GlobalSize(memory);
                    out = Some(std::slice::from_raw_parts(p, size).to_vec());
                    GlobalUnlock(memory);
                }
            }
            CloseClipboard();
            out
        }
    }

    pub fn has_wave() -> bool {
        unsafe { IsClipboardFormatAvailable(CF_WAVE) != 0 }
    }
}

/// The Windows system clipboard.
#[cfg(windows)]
pub struct WindowsClipboard;

#[cfg(windows)]
impl SystemClipboard for WindowsClipboard {
    fn wave(&self) -> Option<Vec<u8>> {
        win::wave()
    }
    fn has_wave(&self) -> bool {
        win::has_wave()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn test_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner())
    }

    struct Fake {
        wave: Option<Vec<u8>>,
    }
    impl SystemClipboard for Fake {
        fn wave(&self) -> Option<Vec<u8>> {
            self.wave.clone()
        }
        fn has_wave(&self) -> bool {
            self.wave.is_some()
        }
    }

    #[test]
    fn the_clipboard_audio_saves_as_a_float_wav() {
        let _g = test_lock();
        {
            let mut clip = editor();
            *clip = ae::silence(1, 22050.0, 10);
            clip.channels[0][3] = 0.5;
        }
        assert!(has_audio_with(&Fake { wave: None }));
        let bytes = wav_with(&Fake { wave: None });
        let mut back = ae::Document::new();
        assert!(ae::decode_wav(&bytes, &mut back));
        assert_eq!(back.audio.frames(), 10);
        assert_eq!(back.audio.sample_rate, 22050.0);
        assert_eq!(back.audio.channels[0][3], 0.5);
        {
            let mut clip = editor();
            *clip = ae::Audio::new();
        }
        assert!(!has_audio_with(&Fake { wave: None }));
        assert!(wav_with(&Fake { wave: None }).is_empty());
    }

    #[test]
    fn the_system_clipboard_comes_first() {
        let _g = test_lock();
        *editor() = ae::Audio::new();
        let system = Fake { wave: Some(b"RIFFsystem".to_vec()) };
        assert_eq!(wav_with(&system), b"RIFFsystem");
        assert!(has_audio_with(&system));
        // an empty system wave falls back to the editor's
        let empty = Fake { wave: Some(Vec::new()) };
        assert!(wav_with(&empty).is_empty()); // the editor is empty too
        // the default platform clipboard: nothing on non-Windows
        #[cfg(not(windows))]
        assert!(system_clipboard().wave().is_none() && !system_clipboard().has_wave());
    }

    #[test]
    fn the_folder_is_the_browser_clipboard_folder() {
        let f = folder();
        assert!(f.ends_with(Path::new("Presets").join("Clipboard files")));
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let dir = std::env::temp_dir().join(format!("lynx-audioclipboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = free_name(&dir, "Take", "wav");
        assert_eq!(a.file_name().unwrap(), "Take.wav");
        std::fs::write(&a, b"x").unwrap();
        let b = free_name(&dir, "Take", ".wav");
        assert_eq!(b.file_name().unwrap(), "Take (2).wav");
        std::fs::write(&b, b"x").unwrap();
        assert_eq!(free_name(&dir, "Take", "wav").file_name().unwrap(), "Take (3).wav");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
