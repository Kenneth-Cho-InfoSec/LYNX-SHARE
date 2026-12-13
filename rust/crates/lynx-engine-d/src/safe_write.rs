//! Checked file writes. Port of `src/engine/SafeWrite.h`.
//!
//! JUCE's `replaceWithData` / `replaceWithText` ignore whether the temporary write worked and
//! then move it over the target: on a full disk a good project was replaced by a truncated one.
//! Here every write is checked, the file is flushed to disk and its size checked, and only then
//! is it moved over the target. On any failure the target is untouched.

use std::io::{self, Write};
use std::path::Path;

fn reason(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "the disk is full".to_owned(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => "the folder can't be written to".to_owned(),
        _ => {
            let text = error.to_string();
            let lower = text.to_lowercase();
            if lower.contains("no space") || lower.contains("quota") || lower.contains("too large") {
                "the disk is full".to_owned()
            } else if lower.contains("permission") || lower.contains("read-only") {
                "the folder can't be written to".to_owned()
            } else if text.is_empty() {
                "the file could not be written".to_owned()
            } else {
                text
            }
        }
    }
}

/// Writes `target` through `write`: a temporary file beside it, every write checked, flushed to
/// disk, size checked, then moved over the target.
pub fn write_with<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut dyn Write) -> io::Result<()>,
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
}
