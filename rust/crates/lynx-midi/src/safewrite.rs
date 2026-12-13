//! One checked way to write a file. Port of `engine/SafeWrite.h`: temporary file beside the
//! target, every write checked, flush + fsync, size check, then the move over the target. On
//! failure the target is untouched and the reason is a message the UI can translate.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// The reason of a failed write, in the user's words ("the disk is full", "the folder can't be
// written to", or the system's text).
pub fn reason_of(err: &io::Error) -> String {
    let text = err.to_string();
    let lower = text.to_lowercase();
    let full = lower.contains("no space")
        || lower.contains("not enough space")
        || lower.contains("disk full")
        || lower.contains("disk is full")
        || lower.contains("too large")
        || lower.contains("quota")
        || matches!(
            err.kind(),
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded | io::ErrorKind::FileTooLarge | io::ErrorKind::WriteZero
        );
    if full {
        return "the disk is full".to_string();
    }
    if lower.contains("permission")
        || lower.contains("access is denied")
        || lower.contains("read-only")
        || lower.contains("read only")
        || matches!(err.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem)
    {
        return "the folder can't be written to".to_string();
    }
    if !text.is_empty() { text } else { "the file could not be written".to_string() }
}

// The free bytes of the volume holding `path`, where the platform can tell (Linux: statvfs).
// Elsewhere there is no volume-stat API here and the reason falls back to the generic text.
#[cfg(all(any(target_os = "linux", target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"), target_pointer_width = "64"))]
fn volume_free_space(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    // glibc's struct statvfs (x86_64); only the fields read are named.
    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        f_type: u32,
        f_spare: [i32; 5],
    }
    unsafe extern "C" {
        fn statvfs(path: *const i8, buf: *mut StatVfs) -> i32;
    }
    let c = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut s = std::mem::MaybeUninit::<StatVfs>::zeroed();
    // SAFETY: the path is a valid C string and the buffer is a full StatVfs for the call to fill.
    let rc = unsafe { statvfs(c.as_ptr(), s.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    let s = unsafe { s.assume_init() };
    let block = if s.f_frsize > 0 { s.f_frsize } else { s.f_bsize };
    Some(s.f_bavail.saturating_mul(block))
}

#[cfg(not(all(any(target_os = "linux", target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"), target_pointer_width = "64")))]
fn volume_free_space(_path: &Path) -> Option<u64> {
    None
}

fn reason_for_free(free: Option<u64>) -> String {
    match free {
        Some(free) if free < 1 << 20 => "the disk is full".to_string(),
        _ => "the file could not be written".to_string(),
    }
}

// A write that stopped short without an error code: the disk is full when the volume has less
// free space than a few buffers, else the generic text.
pub fn reason_of_short_write(path: &Path, err: Option<&io::Error>) -> String {
    match err {
        Some(e) => reason_of(e),
        None => reason_for_free(volume_free_space(path)),
    }
}

struct PositionWriter<'a> {
    file: &'a mut File,
    position: i64,
    max_position: i64,
    failure: Option<String>,
}

impl PositionWriter<'_> {
    fn record(&mut self, e: &io::Error) {
        if self.failure.is_none() {
            self.failure = Some(reason_of(e));
        }
    }
}

impl Write for PositionWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.file.write(buf) {
            Ok(n) => {
                self.position += n as i64;
                self.max_position = self.max_position.max(self.position);
                Ok(n)
            }
            Err(e) => {
                self.record(&e);
                Err(e)
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self.file.flush() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.record(&e);
                Err(e)
            }
        }
    }
}

impl Seek for PositionWriter<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self.file.seek(pos) {
            Ok(p) => {
                self.position = p as i64;
                Ok(p)
            }
            Err(e) => {
                self.record(&e);
                Err(e)
            }
        }
    }
}

fn temporary_beside(target: &Path) -> Option<(PathBuf, File)> {
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = target.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    for _ in 0..100 {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".{name}.{}.{n}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => return Some((path, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

fn write_checked<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut PositionWriter<'_>) -> bool,
{
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !parent.is_dir() && fs::create_dir_all(parent).is_err() {
        return Err("the folder can't be written to".to_string());
    }
    let Some((temp_path, mut file)) = temporary_beside(target) else {
        return Err("the folder can't be written to".to_string());
    };

    let (failure, position) = {
        let mut writer = PositionWriter { file: &mut file, position: 0, max_position: 0, failure: None };
        let ok = write(&mut writer);
        let mut failure = writer.failure.take();
        if failure.is_none() && !ok {
            failure = Some(reason_of_short_write(&temp_path, None));
        }
        if failure.is_none() {
            if let Err(e) = writer.file.flush() {
                failure = Some(reason_of(&e));
            } else if let Err(e) = writer.file.sync_all() {
                failure = Some(reason_of(&e));
            }
        }
        (failure, writer.position)
    };
    drop(file);

    if let Some(why) = failure {
        let _ = fs::remove_file(&temp_path);
        return Err(why);
    }
    if fs::metadata(&temp_path).map(|m| m.len() as i64).unwrap_or(-1) != position {
        let _ = fs::remove_file(&temp_path);
        return Err("the disk is full".to_string());
    }
    if fs::rename(&temp_path, target).is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err("the file could not be replaced (in use by another program, or the folder can't be written to)".to_string());
    }
    Ok(())
}

// Writes `target` through `write` (which writes to the stream and returns false on its own
// failure): temporary file, checks, flush, size check, then the move.
pub fn write_with<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut dyn Write) -> io::Result<bool>,
{
    write_checked(target, |out| match write(out) {
        Ok(ok) => ok,
        Err(e) => {
            out.record(&e);
            false
        }
    })
}

// A stream a writer may own (an audio format writer, a zip builder) while writing.
pub trait HandedStream: Write + Seek {}
impl<T: Write + Seek + ?Sized> HandedStream for T {}

// writeWith for a writer that takes its stream: the furthest byte written is the file's end (a
// WAV writer seeks back to its header when it closes).
pub fn write_with_handed_stream<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut dyn HandedStream) -> bool,
{
    write_checked(target, |out| {
        let ok = write(out);
        let end = out.max_position;
        ok && out.seek(SeekFrom::Start(end as u64)).is_ok()
    })
}

pub fn write_data(target: &Path, data: &[u8]) -> Result<(), String> {
    write_with(target, |out| {
        out.write_all(data)?;
        Ok(true)
    })
}

// File::replaceWithText's arguments and bytes (JUCE's defaults: no BOM, "\r\n" line endings;
// `line_feed` None = as they are).
pub fn write_text(target: &Path, text: &str, as_unicode: bool, write_header_bytes: bool, line_feed: Option<&str>) -> Result<(), String> {
    write_with(target, |out| {
        let text = match line_feed {
            Some(lf) => text.replace('\n', lf),
            None => text.to_string(),
        };
        if as_unicode {
            if write_header_bytes {
                out.write_all(&[0xFF, 0xFE])?;
            }
            for unit in text.encode_utf16() {
                out.write_all(&unit.to_le_bytes())?;
            }
        } else {
            out.write_all(text.as_bytes())?;
        }
        Ok(true)
    })
}

// Drop-ins for juce::File::replaceWithText / replaceWithData where only true / false is used.
pub fn replace_with_text(target: &Path, text: &str, as_unicode: bool, write_header_bytes: bool, line_feed: Option<&str>) -> bool {
    write_text(target, text, as_unicode, write_header_bytes, line_feed).is_ok()
}

pub fn replace_with_data(target: &Path, data: &[u8]) -> bool {
    write_data(target, data).is_ok()
}

// A copy of `source` (File::copyFileTo checks nothing either): 4 MB blocks through a checked write.
pub fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    let mut input = File::open(source).map_err(|e| reason_of(&e))?;
    let total = input.metadata().map(|m| m.len()).unwrap_or(0);
    write_with(target, |out| {
        let mut buffer = vec![0u8; 4 << 20];
        let mut copied = 0u64;
        loop {
            let n = input.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n])?;
            copied += n as u64;
        }
        Ok(copied == total)
    })
}

// The failure of a stream that outlives its writer.
#[derive(Clone, Default)]
pub struct StreamState(Arc<Mutex<Option<String>>>);

impl StreamState {
    pub fn failed(&self) -> bool {
        self.0.lock().map(|g| g.is_some()).unwrap_or(true)
    }
    pub fn reason(&self) -> String {
        self.0.lock().ok().and_then(|g| g.clone()).unwrap_or_default()
    }
    fn fail(&self, why: String) {
        if let Ok(mut g) = self.0.lock() {
            if g.is_none() {
                *g = Some(why);
            }
        }
    }
}

// For a writer that owns its stream: a file stream that keeps its own failure in `state`, which
// outlives it, so the caller can tell after the writer is gone whether every byte got out.
pub struct CheckedFileStream {
    out: File,
    path: PathBuf,
    state: StreamState,
}

impl CheckedFileStream {
    pub fn open(path: &Path, state: StreamState) -> io::Result<Self> {
        match OpenOptions::new().write(true).create(true).truncate(true).open(path) {
            Ok(out) => Ok(Self { out, path: path.to_path_buf(), state }),
            Err(e) => {
                state.fail(reason_of_short_write(path, Some(&e)));
                Err(e)
            }
        }
    }
    pub fn opened_ok(&self) -> bool {
        !self.state.failed()
    }
    pub fn state(&self) -> StreamState {
        self.state.clone()
    }
    fn fail(&self, e: &io::Error) {
        self.state.fail(reason_of_short_write(&self.path, Some(e)));
    }
}

impl Write for CheckedFileStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self.out.write(buf) {
            Ok(n) => Ok(n),
            Err(e) => {
                self.fail(&e);
                Err(e)
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self.out.flush() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.fail(&e);
                Err(e)
            }
        }
    }
}

impl Seek for CheckedFileStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self.out.seek(pos) {
            Ok(p) => Ok(p),
            Err(e) => {
                self.fail(&e);
                Err(e)
            }
        }
    }
}

impl Drop for CheckedFileStream {
    fn drop(&mut self) {
        if let Err(e) = self.out.flush() {
            self.fail(&e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lynx_safewrite_{}_{}", std::process::id(), name))
    }

    #[test]
    fn reasons_are_translated() {
        assert_eq!(reason_of(&io::Error::from(ErrorKind::StorageFull)), "the disk is full");
        assert_eq!(reason_of(&io::Error::from(ErrorKind::QuotaExceeded)), "the disk is full");
        assert_eq!(reason_of(&io::Error::from(ErrorKind::PermissionDenied)), "the folder can't be written to");
        assert_eq!(reason_of(&io::Error::new(ErrorKind::Other, "disk full")), "the disk is full");
        assert_eq!(reason_of(&io::Error::new(ErrorKind::Other, "read-only file system")), "the folder can't be written to");
        assert_eq!(reason_of(&io::Error::new(ErrorKind::Other, "weird")), "weird");
        assert_eq!(reason_of_short_write(Path::new("."), None), reason_for_free(volume_free_space(Path::new("."))));
        assert_eq!(reason_for_free(Some(512 * 1024)), "the disk is full");
        assert_eq!(reason_for_free(Some(16 << 20)), "the file could not be written");
        assert_eq!(reason_for_free(None), "the file could not be written");
        #[cfg(all(any(target_os = "linux", target_os = "macos", target_os = "freebsd", target_os = "openbsd", target_os = "netbsd", target_os = "dragonfly"), target_pointer_width = "64"))]
        assert!(volume_free_space(Path::new(".")).is_some());
    }

    #[test]
    fn a_good_write_replaces_the_target() {
        let path = temp("good");
        std::fs::write(&path, b"old").unwrap();
        write_data(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_failed_write_leaves_the_target_untouched() {
        let path = temp("failed");
        std::fs::write(&path, b"old").unwrap();
        let why = write_with(&path, |out| {
            out.write_all(b"half")?;
            Ok(false)
        });
        assert!(why.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        let why = write_with(&path, |_| Err(io::Error::from(ErrorKind::StorageFull)));
        assert_eq!(why.unwrap_err(), "the disk is full");
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_unwritable_folder_is_reported() {
        let file = temp("blocking_file");
        std::fs::write(&file, b"x").unwrap();
        let path = file.join("child").join("out.mid");
        assert_eq!(write_data(&path, b"x").unwrap_err(), "the folder can't be written to");
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn text_line_endings_follow_juce() {
        let path = temp("text");
        write_text(&path, "a\nb", false, false, Some("\r\n")).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a\r\nb");
        write_text(&path, "a\nb", false, false, None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"a\nb");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_handed_writer_may_seek_back_to_its_header() {
        let path = temp("handed");
        write_with_handed_stream(&path, |out| {
            // a WAV-like header written last, after the body
            out.write_all(&[0u8; 44]).unwrap();
            out.write_all(&[1u8; 100]).unwrap();
            out.seek(SeekFrom::Start(0)).unwrap();
            out.write_all(b"RIFF").unwrap();
            out.seek(SeekFrom::Start(44)).unwrap();
            true
        })
        .unwrap();
        let data = std::fs::read(&path).unwrap();
        assert_eq!(data.len(), 144);
        assert_eq!(&data[..4], b"RIFF");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_handed_writer_that_fails_leaves_the_target() {
        let path = temp("handed_fail");
        std::fs::write(&path, b"old").unwrap();
        let why = write_with_handed_stream(&path, |out| {
            out.write_all(b"new").unwrap();
            false
        });
        assert!(why.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_checked_stream_keeps_its_failure_after_it_is_gone() {
        let path = temp("checked");
        let state = StreamState::default();
        {
            let mut stream = CheckedFileStream::open(&path, state.clone()).unwrap();
            stream.write_all(b"hello").unwrap();
            stream.seek(SeekFrom::Start(0)).unwrap();
            stream.write_all(b"H").unwrap();
            stream.seek(SeekFrom::Start(0)).unwrap();
        }
        assert!(!state.failed());
        assert_eq!(std::fs::read(&path).unwrap(), b"Hello");
        let _ = std::fs::remove_file(&path);

        // /dev/full fails every write with ENOSPC
        if Path::new("/dev/full").exists() {
            let state = StreamState::default();
            {
                let mut stream = CheckedFileStream::open(Path::new("/dev/full"), state.clone()).unwrap();
                let _ = stream.write_all(b"x");
            }
            assert!(state.failed());
            assert_eq!(state.reason(), "the disk is full");
        }
    }

    #[test]
    fn copy_file_copies_the_bytes() {
        let source = temp("copy_src");
        let target = temp("copy_dst");
        std::fs::write(&source, b"payload").unwrap();
        copy_file(&source, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"payload");
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&target);
    }
}
