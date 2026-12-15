//! Checked file writes. Port of `src/engine/SafeWrite.h`.
//!
//! JUCE's `replaceWithData` / `replaceWithText` ignore whether the temporary write worked and
//! then move it over the target: on a full disk a good project was replaced by a truncated one.
//! Here every write is checked, the file is flushed to disk and its size checked, and only then
//! is it moved over the target. On any failure the target is untouched.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// `reasonOf`: the reason of a failed write, for a message, classified from the system's error
/// text (English; the UI translates the fixed parts).
pub fn reason_of(text: &str) -> String {
    let lower = text.to_lowercase();
    if lower.contains("no space")
        || lower.contains("not enough space")
        || lower.contains("disk full")
        || lower.contains("disk is full")
        || lower.contains("too large")
        || lower.contains("quota")
    {
        "the disk is full".to_owned()
    } else if lower.contains("permission")
        || lower.contains("access is denied")
        || lower.contains("read-only")
        || lower.contains("read only")
    {
        "the folder can't be written to".to_owned()
    } else if !text.is_empty() {
        text.to_owned()
    } else {
        "the file could not be written".to_owned()
    }
}

/// `reasonOfShortWrite`: a write that stopped short without an error (`message` is the failure's
/// text when there is one). Without one, the disk is full when the volume has less than 1 MiB
/// free (`bytes_free_on_volume` is `None` when the volume's free space is unknown).
pub fn reason_of_short_write(message: Option<&str>, bytes_free_on_volume: Option<i64>) -> String {
    if let Some(message) = message {
        return reason_of(message);
    }
    match bytes_free_on_volume {
        Some(free) if (0..(1 << 20)).contains(&free) => "the disk is full".to_owned(),
        _ => "the file could not be written".to_owned(),
    }
}

fn reason(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "the disk is full".to_owned(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => "the folder can't be written to".to_owned(),
        _ => reason_of(&error.to_string()),
    }
}

/// Writes `target` through `write`: a temporary file beside it, every write checked, flushed to
/// disk, size checked, then moved over the target.
pub fn write_with<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut dyn Write) -> io::Result<()>,
{
    write_with_file(target, |out| write(out))
}

fn write_with_file<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        if !parent.is_dir() {
            std::fs::create_dir_all(parent).map_err(|_| "the folder can't be written to".to_owned())?;
        }
    }
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let token = crate::remote_files::random_token()?;
    let temporary = parent.unwrap_or_else(|| Path::new(".")).join(format!(".{name}.{token}.tmp"));

    let result = (|| -> io::Result<u64> {
        let mut out = std::fs::File::create(&temporary)?;
        write(&mut out)?;
        out.flush()?;
        out.sync_all()?;
        Ok(out.metadata()?.len())
    })();
    let written = match result {
        Ok(n) => n,
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            return Err(reason(&error));
        }
    };
    match std::fs::metadata(&temporary) {
        Ok(meta) if meta.len() == written => {}
        _ => {
            let _ = std::fs::remove_file(&temporary);
            return Err("the disk is full".to_owned());
        }
    }
    if let Err(error) = replace(&temporary, target) {
        let _ = std::fs::remove_file(&temporary);
        return Err(if error.kind() == io::ErrorKind::PermissionDenied {
            "the file could not be replaced (in use by another program, or the folder can't be written to)".to_owned()
        } else {
            reason(&error)
        });
    }
    Ok(())
}

#[cfg(unix)]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

#[cfg(not(unix))]
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    if to.exists() {
        std::fs::remove_file(to)?;
    }
    std::fs::rename(from, to)
}

/// Writes `data` to `target` atomically.
pub fn write_data(target: &Path, data: &[u8]) -> Result<(), String> {
    write_with(target, |out| out.write_all(data))
}

/// Writes `text` to `target` atomically with JUCE's default `\r\n` line endings.
pub fn write_text(target: &Path, text: &str) -> Result<(), String> {
    write_text_with(target, text, "\r\n")
}

pub fn write_text_with(target: &Path, text: &str, line_feed: &str) -> Result<(), String> {
    write_with(target, |out| {
        let normalised = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut body = String::with_capacity(normalised.len() + normalised.matches('\n').count() * line_feed.len());
        let mut rest = normalised.as_str();
        while let Some(at) = rest.find('\n') {
            body.push_str(&rest[..at]);
            body.push_str(line_feed);
            rest = &rest[at + 1..];
        }
        body.push_str(rest);
        out.write_all(body.as_bytes())
    })
}

/// The stream `write_with_handed_stream` hands over (`writeWithHandedStream`'s `Borrowed`):
/// writes go to the temporary file and the furthest byte written is remembered, so the file can
/// be positioned at its end once the writer that owns the stream (a WAV writer seeks back to its
/// header when it closes) is gone.
pub struct BorrowedStream<'a> {
    inner: &'a mut File,
    end: u64,
}

impl BorrowedStream<'_> {
    /// The furthest byte position written so far.
    pub fn end(&self) -> u64 {
        self.end
    }
}

impl Write for BorrowedStream<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        if let Ok(position) = self.inner.stream_position() {
            self.end = self.end.max(position);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl Seek for BorrowedStream<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// `writeWithHandedStream`: `write_with` for a writer that takes its stream and must be done with
/// it when `write` returns. Afterwards the file is positioned at the furthest byte written (a
/// WAV writer seeks back to its header when it closes).
pub fn write_with_handed_stream<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut BorrowedStream) -> io::Result<()>,
{
    write_with_file(target, |out| {
        let end = out.stream_position().unwrap_or(0);
        let mut borrowed = BorrowedStream { inner: &mut *out, end };
        let result = write(&mut borrowed);
        let end = borrowed.end;
        drop(borrowed);
        result?;
        out.seek(SeekFrom::Start(end))?;
        Ok(())
    })
}

/// `copyFile`: a checked copy of `source` to `target`, in 4 MiB blocks (JUCE's stream copy goes
/// 8 KiB at a time); the byte count must match the source's length.
pub fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    let mut input = File::open(source).map_err(|error| reason(&error))?;
    let total = input.metadata().map(|meta| meta.len()).unwrap_or(u64::MAX);
    let mut copied: u64 = 0;
    write_with(target, |out| {
        let mut buffer = vec![0u8; 4 << 20];
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            copied += read as u64;
        }
        Ok(())
    })?;
    if copied != total {
        return Err(reason_of_short_write(None, None));
    }
    Ok(())
}

/// `StreamState`: a checked stream's failure record, kept in shared state that outlives the
/// stream, so the caller can tell after the stream is gone whether every byte got out.
pub struct StreamState {
    failed: AtomicBool,
    reason: Mutex<String>,
}

impl StreamState {
    pub fn new() -> Self {
        Self { failed: AtomicBool::new(false), reason: Mutex::new(String::new()) }
    }

    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }

    pub fn reason(&self) -> String {
        self.reason.lock().map(|reason| reason.clone()).unwrap_or_default()
    }
}

impl Default for StreamState {
    fn default() -> Self {
        Self::new()
    }
}

/// `CheckedFileStream`: a file stream that keeps its own failure in `state`, which outlives it.
/// Opening is `File::create` (truncate); every failed write, flush or seek is recorded (the
/// first failure's reason wins), as is a flush failure when the stream goes away.
pub struct CheckedFileStream {
    out: Option<File>,
    state: Arc<StreamState>,
}

impl CheckedFileStream {
    pub fn new(path: &Path, state: Arc<StreamState>) -> Self {
        match File::create(path) {
            Ok(out) => Self { out: Some(out), state },
            Err(error) => {
                let stream = Self { out: None, state };
                stream.fail(&error);
                stream
            }
        }
    }

    pub fn opened_ok(&self) -> bool {
        self.out.is_some()
    }

    fn fail(&self, error: &io::Error) {
        if !self.state.failed.swap(true, Ordering::SeqCst) {
            if let Ok(mut slot) = self.state.reason.lock() {
                *slot = reason(error);
            }
        }
    }
}

impl Write for CheckedFileStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let result = match self.out.as_mut() {
            Some(out) => out.write(buf),
            None => Err(io::Error::new(io::ErrorKind::BrokenPipe, "stream not open")),
        };
        match result {
            Err(error) => {
                self.fail(&error);
                Err(error)
            }
            ok => ok,
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let result = match self.out.as_mut() {
            Some(out) => out.flush(),
            None => Ok(()),
        };
        match result {
            Err(error) => {
                self.fail(&error);
                Err(error)
            }
            ok => ok,
        }
    }
}

impl Seek for CheckedFileStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let result = match self.out.as_mut() {
            Some(out) => out.seek(pos),
            None => Err(io::Error::new(io::ErrorKind::BrokenPipe, "stream not open")),
        };
        match result {
            Err(error) => {
                self.fail(&error);
                Err(error)
            }
            ok => ok,
        }
    }
}

impl Drop for CheckedFileStream {
    fn drop(&mut self) {
        let result = match self.out.as_mut() {
            Some(out) => out.flush(),
            None => Ok(()),
        };
        if let Err(error) = result {
            self.fail(&error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_atomically_and_leaves_the_target_on_failure() {
        let dir = std::env::temp_dir().join(format!("lynx-safewrite-{}", crate::remote_files::random_token().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("project.lynx");
        write_text(&file, "line one\nline two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "line one\r\nline two\r\n");

        let failed = write_with(&file, |out| {
            out.write_all(b"partial")?;
            Err(std::io::Error::other("boom"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "line one\r\nline two\r\n", "target changed after a failed write");
        let leftovers: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name() != "project.lynx").collect();
        assert!(leftovers.is_empty(), "temporary file left behind");

        write_data(&file, b"exact bytes").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"exact bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn temp_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("lynx-safewrite-{}", crate::remote_files::random_token().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // reasonOf / reasonOfShortWrite (SafeWrite.h:28-48): every substring of the classification
    #[test]
    fn reason_classification_matches_the_cpp_strings() {
        for text in ["No space left on device", "not enough space", "DISK FULL", "the disk is full", "File too large", "Quota exceeded"] {
            assert_eq!(reason_of(text), "the disk is full", "{text}");
        }
        for text in ["Permission denied", "Access is denied", "read-only file system", "a READ ONLY medium"] {
            assert_eq!(reason_of(text), "the folder can't be written to", "{text}");
        }
        assert_eq!(reason_of("something else entirely"), "something else entirely");
        assert_eq!(reason_of(""), "the file could not be written");
        // a failed status decides by its text; a short write by the volume's free space (< 1 MiB)
        assert_eq!(reason_of_short_write(Some("Permission denied"), Some(0)), "the folder can't be written to");
        assert_eq!(reason_of_short_write(None, Some(0)), "the disk is full");
        assert_eq!(reason_of_short_write(None, Some((1 << 20) - 1)), "the disk is full");
        assert_eq!(reason_of_short_write(None, Some(1 << 20)), "the file could not be written");
        assert_eq!(reason_of_short_write(None, Some(-1)), "the file could not be written");
        assert_eq!(reason_of_short_write(None, None), "the file could not be written");
    }

    // Iox190rmCheck.inc §6, handed stream: a writer that seeks back (a WAV writer rewriting its
    // header) still yields the whole file, and a failing writer leaves the file in place
    #[test]
    fn handed_stream_positions_at_the_furthest_byte() {
        let dir = temp_dir();
        let file = dir.join("take.wav");
        write_text(&file, "an older take").unwrap();
        write_with_handed_stream(&file, |stream| {
            stream.write_all(b"0123456789")?;
            stream.seek(SeekFrom::Start(2))?;
            stream.write_all(b"XY")
        })
        .unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"01XY456789");

        let failed = write_with_handed_stream(&file, |stream| {
            stream.write_all(b"half")?;
            Err(io::Error::other("boom"))
        });
        assert!(failed.is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"01XY456789", "target changed after a failed handed write");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_file_checks_the_byte_count() {
        let dir = temp_dir();
        let source = dir.join("source.bin");
        let target = dir.join("nested").join("copy.bin");
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &bytes).unwrap();
        copy_file(&source, &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), bytes);

        let missing = dir.join("missing.bin");
        assert!(copy_file(&missing, &target).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), bytes, "target changed when the source did not open");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checked_file_stream_records_its_failure_in_the_shared_state() {
        let dir = temp_dir();
        let state = Arc::new(StreamState::new());
        let path = dir.join("checked.bin");
        {
            let mut stream = CheckedFileStream::new(&path, Arc::clone(&state));
            assert!(stream.opened_ok());
            stream.write_all(b"kept").unwrap();
            stream.seek(SeekFrom::Start(0)).unwrap();
            stream.write_all(b"KEPT").unwrap();
        }
        assert!(!state.failed());
        assert_eq!(std::fs::read(&path).unwrap(), b"KEPT");

        #[cfg(unix)]
        {
            let full_state = Arc::new(StreamState::new());
            let mut stream = CheckedFileStream::new(Path::new("/dev/full"), Arc::clone(&full_state));
            assert!(stream.opened_ok());
            assert!(stream.write_all(b"cannot land").is_err());
            assert!(full_state.failed());
            assert_eq!(full_state.reason(), "the disk is full");
            drop(stream);
            assert_eq!(full_state.reason(), "the disk is full", "a later failure must not replace the first reason");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
