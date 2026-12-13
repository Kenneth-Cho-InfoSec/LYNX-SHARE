//! Port of `src/engine/SafeWrite.h`: one checked way to write a file.
//!
//! A temporary file beside the target, every write checked, a flush to the disk, the size checked on
//! disk, and only then the move over the target. On any failure the target is untouched, the temporary
//! file is deleted and the error says why ("the disk is full", "the folder can't be written to", or the
//! system's text).

use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// The reason of a failed write, for a message (English; the UI translates the fixed parts).
pub fn reason_of(error: &io::Error) -> String {
    if let Some(code) = error.raw_os_error() {
        // ENOSPC (Linux / macOS), ERROR_DISK_FULL / ERROR_HANDLE_DISK_FULL (Windows), EDQUOT
        if matches!(code, 28 | 112 | 39 | 122 | 69) {
            return "the disk is full".to_string();
        }
        // EACCES / EPERM, ERROR_ACCESS_DENIED, EROFS
        if matches!(code, 13 | 1 | 5 | 30) {
            return "the folder can't be written to".to_string();
        }
    }
    match error.kind() {
        io::ErrorKind::PermissionDenied => "the folder can't be written to".to_string(),
        io::ErrorKind::WriteZero => "the disk is full".to_string(),
        _ => {
            let text = error.to_string();
            let lower = text.to_lowercase();
            if lower.contains("no space") || lower.contains("disk full") || lower.contains("quota") {
                "the disk is full".to_string()
            } else if lower.contains("permission") || lower.contains("read-only") {
                "the folder can't be written to".to_string()
            } else if !text.is_empty() {
                text
            } else {
                "the file could not be written".to_string()
            }
        }
    }
}

fn temporary(target: &Path) -> std::path::PathBuf {
    let name = target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.tmp{}", std::process::id()))
}

/// Writes `target` through `write` (which writes to the file and returns false on its own failure):
/// temporary file, checks, flush, size check, then the move.
pub fn write_with<F>(target: &Path, write: F) -> Result<(), String>
where
    F: FnOnce(&mut fs::File) -> io::Result<bool>,
{
    let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err("the folder can't be written to".to_string());
    }
    let temp = temporary(target);
    let result = (|| -> io::Result<bool> {
        let mut file = fs::File::create(&temp)?;
        let ok = write(&mut file)?;
        file.flush()?;
        file.sync_all()?;
        Ok(ok)
    })();
    let written = match result {
        Ok(true) => fs::metadata(&temp).map(|m| m.len()).unwrap_or(0),
        Ok(false) => {
            let _ = fs::remove_file(&temp);
            return Err("the file could not be written".to_string());
        }
        Err(e) => {
            let _ = fs::remove_file(&temp);
            return Err(reason_of(&e));
        }
    };
    let target_size = fs::metadata(&temp).map(|m| m.len()).unwrap_or(0);
    if target_size != written {
        let _ = fs::remove_file(&temp);
        return Err("the disk is full".to_string());
    }
    fs::rename(&temp, target).map_err(|e| {
        let _ = fs::remove_file(&temp);
        reason_of(&e)
    })
}

/// Writes `data` to `target` (the C++ `replaceWithData`).
pub fn replace_with_data(target: &Path, data: &[u8]) -> Result<(), String> {
    write_with(target, |file| {
        file.write_all(data)?;
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_replaces() {
        let dir = std::env::temp_dir().join(format!("lynx-safe-write-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("a.txt");
        assert_eq!(replace_with_data(&file, b"hello").unwrap_err(), "the folder can't be written to");
        fs::create_dir_all(&dir).unwrap();
        replace_with_data(&file, b"hello").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"hello");
        replace_with_data(&file, b"world").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"world");
        // a failed write leaves the good file alone
        let err = write_with(&file, |_| Err(io::Error::from_raw_os_error(28))).unwrap_err();
        assert_eq!(err, "the disk is full");
        assert_eq!(fs::read(&file).unwrap(), b"world");
        // and its own false
        assert!(write_with(&file, |_| Ok(false)).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"world");
        let _ = fs::remove_dir_all(&dir);
    }
}
